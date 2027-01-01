//! The editor-facing API: text, history and the change log tied
//! together, editing selections held by the caller.

mod line_edits;
mod log;
mod selection;

pub use line_edits::LineEdit;
pub use log::{LogError, Version, DEFAULT_LOG_LIMIT};
pub use selection::Selection;

#[cfg(test)]
mod test_doc;
#[cfg(test)]
pub(crate) use test_doc::TestDoc;

use crate::change::Patch;
use crate::command::{Command, Run, Step};
use crate::history::{compose_all, History};
use log::ChangeLog;
use crate::text::{PieceTree, Unit};

/// A document being edited: its text, its history and its change log,
/// always describing the same version.
///
/// - The last step done in the history ends in exactly this text.
/// - The change log holds every patch applied, numbered by
///   [`Version`].
///
/// The selections belong to the caller (ADR 22): a view, a plugin, a
/// "find next" cursor each hold their own [`Selection`] of one region or
/// many, made by [`cursor`](Self::cursor), [`select`](Self::select) or [`selection`](Self::selection), and give it to the commands
/// that edit it. A selection catches up with every change made
/// elsewhere before it is used or read.
///
/// The text changes in two places only: a command
/// ([`run`](Self::run), which maps the selection and makes the undo
/// step, its inverse read before the text changes) and undo and redo,
/// which apply a recorded step.
///
/// Commands never fail on the text: they build their edits from
/// selections, which always fit it. A failure inside would be a
/// bug in texere, so it panics (see "Errors" in docs/architecture.md).
/// What can fail is the selection: see [`LogError`].
///
/// # Undo steps
///
/// Every command that changes the text is one undo step, unless it asks
/// to join the last one ([`Command::step`]); history refuses a join that
/// makes no sense (after an undo, when the cursors moved in between, at
/// the save point). What *should* be one step is the editor's choice:
/// vim joins an insert session, other editors join typing within a word.
///
/// ```
/// use texere::command::prelude::*;
/// use texere::document::Document;
///
/// let mut doc = Document::from_str("hello");
/// let mut caret = doc.cursor(5).unwrap();
/// doc.run(&mut caret, insert("!")).unwrap();
/// assert_eq!(doc.text().to_string(), "hello!");
/// assert_eq!(doc.current(&mut caret).unwrap().primary().head, 6);
/// doc.undo(&mut caret).unwrap();
/// assert_eq!(doc.current(&mut caret).unwrap().primary().head, 5);
/// ```
#[derive(Debug, Default)]
pub struct Document {
    text: PieceTree,
    history: History,
    /// Every patch applied, numbered (ADR 18).
    log: ChangeLog,
}

impl Document {
    /// An empty document.
    pub fn new() -> Self {
        Self::default()
    }

    /// A document holding `text`, with no history.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        Self {
            text: PieceTree::from_str(text),
            ..Self::default()
        }
    }

    /// The text.
    pub fn text(&self) -> &PieceTree {
        &self.text
    }

    /// The undo history.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// The version of the text: it moves on with every patch applied,
    /// by a command, an undo or a redo.
    pub fn version(&self) -> Version {
        self.log.version()
    }

    /// The patches applied since `version`, oldest first: what a
    /// consumer that last saw `version` maps or replays to catch up.
    ///
    /// # Errors
    ///
    /// [`LogError::TooOld`] if the log no longer reaches back that far
    /// (the consumer resyncs), and [`LogError::OtherDocument`] if `version` is another document's.
    pub fn changes_since(&self, version: Version) -> Result<impl ExactSizeIterator<Item = &Patch>, LogError> {
        self.log.since(version)
    }

    /// The patches since `version` as one: for consumers of the text,
    /// such as a language server sending one change. Positions catch up
    /// with [`changes_since`](Self::changes_since), patch by patch:
    /// through one patch, a position at a deletion can land on the other
    /// side of an insert.
    ///
    /// # Errors
    ///
    /// As [`changes_since`](Self::changes_since).
    pub fn changes_since_composed(&self, version: Version) -> Result<Patch, LogError> {
        let patches: Vec<Patch> = self.log.since(version)?.cloned().collect();
        if patches.is_empty() {
            let mut same = Patch::new(); // nothing changed: keep it all
            same.retain(self.text.len());
            return Ok(same);
        }
        Ok(compose_all(patches))
    }

    /// The edits since `version` in lines and columns, the columns
    /// counted in `unit`, in order: each in the text the edits before it
    /// left, as a language server applies the changes of a `didChange`
    /// (`Unit::Utf16` unless it agreed on another) and as tree-sitter
    /// takes edits (`Unit::Bytes`).
    ///
    /// ```
    /// use texere::prelude::*;
    /// use texere::text::{Position, Unit};
    ///
    /// let mut doc = Document::from("fn 🦀() {}");
    /// let sent = doc.version(); // the server has this text
    /// let mut view = doc.cursor(7)?; // after 🦀: byte 7, it takes 4
    /// doc.run(&mut view, insert("x"))?;
    /// let edit = doc.line_edits_since(sent, Unit::Utf16)?.next().unwrap();
    /// assert_eq!((edit.start, edit.old_end), (Position::new(0, 5), Position::new(0, 5)));
    /// assert_eq!(edit.text, "x"); // 🦀 is two UTF-16 units: column 5, not 4
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// With one change since `version`, as when syncing after each
    /// command, the edits borrow their text from the change log. With
    /// several, they are composed first, so each edit is one of the
    /// whole stretch (typed and then deleted text never appears), owning
    /// its text. One line lookup per edit, and scans of the text
    /// involved.
    ///
    /// # Errors
    ///
    /// As [`changes_since`](Self::changes_since): [`LogError::TooOld`]
    /// means the consumer resyncs with the whole text.
    pub fn line_edits_since(
        &self,
        version: Version,
        unit: Unit,
    ) -> Result<impl ExactSizeIterator<Item = LineEdit<'_>>, LogError> {
        let entries: Vec<(&Patch, &str)> = self.log.entries_since(version)?.collect();
        let edits = match entries.as_slice() {
            [] => Vec::new(),
            [(patch, deleted)] => line_edits::edits_of(&self.text, patch, deleted, unit),
            many => {
                let patch = compose_all(many.iter().map(|(patch, _)| (*patch).clone()).collect());
                // The inverses in reverse: the last change is undone first.
                let inverses = many.iter().rev().map(|(patch, deleted)| line_edits::rebuild_inverse(patch, deleted));
                let inverse = compose_all(inverses.collect());
                let edits = line_edits::edits_of(&self.text, &patch, inverse.inserted(), unit);
                edits.into_iter().map(LineEdit::into_owned).collect()
            }
        };
        Ok(edits.into_iter())
    }

    /// The newest patch applied, by a command, an undo or a redo: right
    /// after one of them returns `true`, its patch. `None` if the text
    /// never changed.
    pub fn last_patch(&self) -> Option<&Patch> {
        self.log.last()
    }

    /// Set the most bytes the change log may keep (4 MiB by default);
    /// past it, the oldest patches are dropped. The newest is always
    /// kept.
    pub fn set_change_log_limit(&mut self, bytes: usize) {
        self.log.set_limit(bytes);
    }

    /// Set the most bytes the undo history may keep (see
    /// [`History::set_limit`]); past it, the oldest steps are dropped at
    /// once, as [`set_change_log_limit`](Self::set_change_log_limit)
    /// drops the oldest patches.
    pub fn set_history_limit(&mut self, bytes: usize) {
        self.history.set_limit(bytes);
    }

    /// Copy the text into one fresh buffer, dropping the pieces and the
    /// add buffers that edits left behind (see [`PieceTree::compact`]).
    /// Without it they keep every byte ever typed or pasted, beyond any
    /// history or log limit.
    ///
    /// O(n) in the text, about the cost of loading it, so it is for the
    /// editor to call at a good moment: when saving, when idle. Nothing
    /// else changes: not the text, not the version, so selections stay
    /// current, and undo works as before (patches keep their own text).
    pub fn compact(&mut self) {
        self.text.compact();
    }

    /// Run `command` on every region of `target`:
    /// `doc.run(&mut view, go(Right).over(…))`. A stored command runs by
    /// reference, `doc.run(&mut view, &command)`. See
    /// [`command`](crate::command).
    ///
    /// `target` first catches up with the changes made since it was last
    /// used; if it can't, nothing runs and the error says why. Then the
    /// command edits it. Returns whether the text changed: such a command
    /// is one undo step, however many edits it makes, and its patch is
    /// [`last_patch`](Self::last_patch), for whatever follows the text
    /// (a language server, syntax highlighting). One that doesn't (a
    /// motion) leaves history and the log alone.
    ///
    /// The step is new unless the command asks to join the last one
    /// ([`Command::step`]).
    ///
    /// # Errors
    ///
    /// [`LogError::TooOld`] if `target` lags behind the change log, and
    /// [`LogError::OtherDocument`] if it is another document's. Nothing
    /// runs then, and `target` is left as it was. A command itself never
    /// fails: its edits come from a selection that fits the text.
    pub fn run(&mut self, target: &mut Selection, command: impl Command) -> Result<bool, LogError> {
        self.catch_up(target)?;
        let Self { text, history, log } = self;
        let selection = &mut target.regions;
        let mut cx = Run {
            text,
            selection,
            step: None,
            before: None,
            keep_before: false, // a `Then` sets it (`Command::edits`)
            join: Step::New,
        };
        command.run(&mut cx);
        let (join, step) = (cx.join, cx.step);
        let Some(mut step) = step else {
            return Ok(false);
        };
        // Where the selection is now, after the ops that followed the edits.
        step.set_selection_after(target.regions.clone());
        // The log's copies: history keeps the step. The inverse's text is
        // what the patch deleted; nothing to copy when that is nothing.
        let (patch, deleted) = (step.patch().clone(), step.inverse().inserted().to_owned());
        match join {
            Step::New => history.record(step),
            Step::Join => {
                history.record_merged(step); // or a new step, if it can't join
            }
        }
        log.push(patch, deleted);
        target.version = self.version();
        Ok(true)
    }

    /// Mark the text as saved, for the application to call after writing
    /// it out. Undo comes back to exactly what was saved: no later change
    /// joins the step that ends there.
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// Has the text changed since it was last saved (or opened)? Undoing
    /// back to the saved text makes it unmodified again.
    pub fn is_modified(&self) -> bool {
        !self.history.is_saved()
    }

    /// Take back the last step: the text returns to how it was before
    /// it, and `target` takes the step's selection from then. Undo is
    /// the document's, not a view's: the step may have been made through
    /// another target. Returns
    /// whether there was a step to undo; its patch (the step's inverse)
    /// is [`last_patch`](Self::last_patch).
    ///
    /// # Errors
    ///
    /// [`LogError::OtherDocument`] if `target` is another document's;
    /// nothing is undone then. Never [`LogError::TooOld`]: `target` is
    /// replaced, not caught up.
    pub fn undo(&mut self, target: &mut Selection) -> Result<bool, LogError> {
        if !self.log.owns(target.version) {
            return Err(LogError::OtherDocument);
        }
        let Some(step) = self.history.undo() else {
            return Ok(false);
        };
        self.text.apply(step.inverse()).expect("a step undoes into the text it left");
        target.regions.clone_from(step.selection_before());
        self.log.push(step.inverse().clone(), step.patch().inserted().to_owned());
        target.version = self.version();
        Ok(true)
    }

    /// Do again the last step undone: the text returns to how it was
    /// after it, and `target` takes the step's selection from then. As
    /// [`undo`](Self::undo) otherwise.
    ///
    /// # Errors
    ///
    /// As [`undo`](Self::undo).
    pub fn redo(&mut self, target: &mut Selection) -> Result<bool, LogError> {
        if !self.log.owns(target.version) {
            return Err(LogError::OtherDocument);
        }
        let Some(step) = self.history.redo() else {
            return Ok(false);
        };
        self.text.apply(step.patch()).expect("a step redoes from the text it started on");
        target.regions.clone_from(step.selection_after());
        self.log.push(step.patch().clone(), step.inverse().inserted().to_owned());
        target.version = self.version();
        Ok(true)
    }
}

/// [`Document::from_str`], for `Document::from("…")` and `"…".into()`.
///
/// ```
/// use texere::Document;
///
/// let doc: Document = "hello".into();
/// assert_eq!(doc.text().to_string(), "hello");
/// ```
impl From<&str> for Document {
    fn from(text: &str) -> Self {
        Self::from_str(text)
    }
}

#[cfg(test)]
mod tests;
