//! The editor-facing API: text, selections and history tied together.

mod log;
mod tracked;

pub use log::{LogError, Version, DEFAULT_LOG_LIMIT};
pub use tracked::{Trackable, Tracked};

use crate::change::Patch;
use crate::command::{Command, Run, Step};
use crate::history::{compose_all, History};
use log::ChangeLog;
use crate::selection::{Selection, SelectionSet};
use crate::text::{Bias, PieceTree};

/// A document being edited: its text, its selections and its history,
/// always describing the same version.
///
/// - The selections always fit the text: inside it, on char boundaries.
/// - The last step done in the history ends in exactly this text.
///
/// The layers below can't promise this, each seeing only its own part,
/// so the text changes in two places only: a command
/// ([`run`](Self::run), which maps the selections and makes the undo
/// step, its inverse read before the text changes) and undo and redo,
/// which apply a recorded step.
///
/// Commands never fail: they build their edits from the selections,
/// which the document keeps valid. A failure inside would be a bug in
/// texere, so it panics (see "Errors" in docs/architecture.md).
///
/// # Undo steps
///
/// Every command that changes the text is one undo step, unless it asks
/// to join the last one ([`Command::step`]); history refuses a join that
/// makes no sense (after an undo, when the cursors moved in between, at
/// the save point). What *should* be one step is the editor's choice:
/// vim joins an insert session, other editors join typing within a word.
#[derive(Debug, Default)]
pub struct Document {
    text: PieceTree,
    selections: SelectionSet,
    history: History,
    /// Every patch applied, numbered (ADR 18).
    log: ChangeLog,
}

impl Document {
    /// An empty document with a cursor at 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// A document holding `text`, with a cursor at its start and no
    /// history.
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

    /// The selections, in document order.
    pub fn selections(&self) -> &SelectionSet {
        &self.selections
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
    /// [`LogError::TooOld`] if the log no longer reaches back that far
    /// (the consumer resyncs).
    pub fn changes_since(&self, version: Version) -> Result<impl ExactSizeIterator<Item = &Patch>, LogError> {
        self.log.since(version)
    }

    /// The patches since `version` as one: for consumers of the text,
    /// such as a language server sending one change. Positions catch up
    /// with [`changes_since`](Self::changes_since), patch by patch:
    /// through one patch, a position at a deletion can land on the other
    /// side of an insert.
    pub fn changes_since_composed(&self, version: Version) -> Result<Patch, LogError> {
        let patches: Vec<Patch> = self.log.since(version)?.cloned().collect();
        if patches.is_empty() {
            let mut same = Patch::new(); // nothing changed: keep it all
            same.retain(self.text.len());
            return Ok(same);
        }
        Ok(compose_all(patches))
    }

    /// Set the most bytes the change log may keep (4 MiB by default);
    /// past it, the oldest patches are dropped. The newest is always
    /// kept.
    pub fn set_change_log_limit(&mut self, bytes: usize) {
        self.log.set_limit(bytes);
    }

    /// Set the most bytes the undo history may keep (see
    /// [`History::set_limit`]); past it, the oldest steps are dropped.
    pub fn set_history_limit(&mut self, bytes: usize) {
        self.history.set_limit(bytes);
    }

    /// Put the selections at `selections`, e.g. after a click or a drag.
    ///
    /// Positions from outside may be imprecise (a click mapped into the
    /// middle of a char, past the end of the text), so they are snapped
    /// to the nearest valid position rather than rejected: past the end →
    /// the end, inside a char → its start. Goal columns are kept, so
    /// saved selections come back whole. Selections that collide after
    /// snapping merge.
    pub fn set_selections(&mut self, selections: SelectionSet) {
        self.selections = selections.transform(|s| self.clip(s));
    }

    /// Add a cursor at `pos` (snapped like `set_selections`), e.g. after
    /// an alt+click. It becomes the primary selection; if it lands in or
    /// at the edge of an existing selection, they merge.
    pub fn add_cursor(&mut self, pos: usize) {
        let cursor = Selection::cursor(self.text.clip(pos, Bias::Left));
        self.selections = SelectionSet::new(cursor, self.selections.iter().copied());
    }

    /// `selection` with both ends on valid positions, its goal column
    /// kept.
    fn clip(&self, selection: Selection) -> Selection {
        Selection {
            anchor: self.text.clip(selection.anchor, Bias::Left),
            head: self.text.clip(selection.head, Bias::Left),
            ..selection
        }
    }

    /// Run `command` on every selection: `doc.run(go(Right).over(…))`.
    /// A stored command runs by reference, `doc.run(&command)`. See
    /// [`command`](crate::command).
    ///
    /// A command that changes the text is one undo step, however many
    /// edits it makes, and returns its patch, for whatever follows the
    /// text (a language server, syntax highlighting, the view): borrowed
    /// from the change log, so clone it to keep it. One that doesn't (a
    /// motion) returns `None` and leaves history and the log alone.
    ///
    /// The step is new unless the command asks to join the last one
    /// ([`Command::step`]).
    pub fn run(&mut self, command: impl Command) -> Option<&Patch> {
        let mut cx = Run {
            text: &mut self.text,
            selections: &mut self.selections,
            step: None,
            before: None,
            join: Step::New,
        };
        command.run(&mut cx);
        let join = cx.join;
        let mut step = cx.step?;
        // Where the selections are now, after the ops that followed the edits.
        step.set_selections_after(self.selections.clone());
        let patch = step.patch().clone(); // the log's copy: history keeps the step
        match join {
            Step::New => self.history.record(step),
            Step::Join => {
                self.history.record_merged(step); // or a new step, if it can't join
            }
        }
        Some(self.log.push(patch))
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

    /// Take back the last step: the text and the selections return to
    /// how they were before it. Returns the patch applied (the step's
    /// inverse, borrowed from the change log), or `None` if there is
    /// nothing to undo.
    pub fn undo(&mut self) -> Option<&Patch> {
        let step = self.history.undo()?;
        self.text.apply(step.inverse()).expect("a step undoes into the text it left");
        self.selections = step.selections_before().clone();
        Some(self.log.push(step.inverse().clone()))
    }

    /// Do again the last step undone: the text and the selections return
    /// to how they were after it. Returns the patch applied (borrowed from
    /// the change log), or `None` if there is nothing to redo.
    pub fn redo(&mut self) -> Option<&Patch> {
        let step = self.history.redo()?;
        self.text.apply(step.patch()).expect("a step redoes from the text it started on");
        self.selections = step.selections_after().clone();
        Some(self.log.push(step.patch().clone()))
    }
}

#[cfg(test)]
mod tests;
