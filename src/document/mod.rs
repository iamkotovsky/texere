//! The editor-facing API: text, selections and history tied together.

use std::ops::Range;

use crate::change::{Edit, Operation, Patch};
use crate::history::{History, Transaction};
use crate::selection::{Selection, SelectionSet};
use crate::text::{Bias, PieceTree};

/// A document being edited: its text, its selections and its history,
/// always describing the same version.
///
/// - The selections always fit the text: inside it, on char boundaries.
/// - The last step done in the history ends in exactly this text.
///
/// The layers below can't promise this, each seeing only its own part,
/// so every change goes through one place (`change`) that applies the
/// patch to the text, maps the selections and records the step, in that
/// order. Undo and redo apply a recorded step the same way.
///
/// Commands never fail: they build their edits from the selections,
/// which the document keeps valid. A failure inside would be a bug in
/// texere, so it panics (see "Errors" in PLAN.md).
///
/// Every command returns the patch it applied, for whoever else follows
/// the text (a language server, syntax highlighting, the view).
///
/// # Undo steps
///
/// Edits of the same kind in a row make one undo step: typing a word,
/// pressing Backspace several times. A new step starts when the kind
/// changes, when the cursor moved elsewhere in between (history checks
/// that the selections continue), after undo or redo, and when the
/// application calls [`break_group`](Self::break_group) (on a pause, a
/// save, losing focus). A paste is always a step of its own.
#[derive(Debug, Default)]
pub struct Document {
    text: PieceTree,
    selections: SelectionSet,
    history: History,
    /// The kind of the last edit while its undo step is still open for
    /// more of the same; `None` once it is closed.
    open_group: Option<EditKind>,
}

/// What a command does, for grouping edits into undo steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Typing,
    DeleteBackward,
    DeleteForward,
    /// Never grouped: a paste, or anything that should undo on its own.
    Single,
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

    /// Put the selections at `selections`, e.g. after a click or a drag.
    ///
    /// Positions from outside may be imprecise (a click mapped into the
    /// middle of a char, past the end of the text), so they are snapped
    /// to the nearest valid position rather than rejected: past the end →
    /// the end, inside a char → its start. Selections that collide after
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

    /// `selection` with both ends on valid positions.
    fn clip(&self, selection: Selection) -> Selection {
        Selection::new(
            self.text.clip(selection.anchor, Bias::Left),
            self.text.clip(selection.head, Bias::Left),
        )
    }

    /// The left arrow. A cursor moves one char left (staying at the
    /// start); a selection collapses to a cursor at its start, as editors
    /// do, instead of moving.
    ///
    /// With `extend` (shift+left) every head moves one char left and the
    /// anchor stays: a cursor starts a selection, a selection grows or
    /// shrinks.
    ///
    /// ```text
    /// "ab|c"   →  "a|bc"        "a[bc]"  →  "a|bc"
    /// extend:     "a[b|c"  (anchor 2, head 1)
    /// ```
    ///
    /// Moving the cursor also ends the open undo step: history sees that
    /// the next edit doesn't start where the last one left the cursor.
    pub fn move_left(&mut self, extend: bool) {
        self.move_heads(extend, Selection::start, |text, pos| text.prev_char_boundary(pos));
    }

    /// The right arrow: as `move_left`, to the right. A selection
    /// collapses to its end; a cursor at the end stays.
    pub fn move_right(&mut self, extend: bool) {
        self.move_heads(extend, Selection::end, |text, pos| text.next_char_boundary(pos));
    }

    /// Move every head to `step(head)` (none: it stays), keeping anchors
    /// with `extend`. Without it a cursor becomes a cursor at the new
    /// place, and a selection a cursor at `collapse_to`, one of its ends.
    fn move_heads(
        &mut self,
        extend: bool,
        collapse_to: fn(&Selection) -> usize,
        step: impl Fn(&PieceTree, usize) -> Option<usize>,
    ) {
        let text = &self.text;
        self.selections = self.selections.transform(|s| {
            let moved = || step(text, s.head).unwrap_or(s.head);
            if extend {
                Selection::new(s.anchor, moved())
            } else if s.is_cursor() {
                Selection::cursor(moved())
            } else {
                Selection::cursor(collapse_to(&s))
            }
        });
    }

    /// Type `text` at every selection: it replaces what is selected, or
    /// goes in at the cursor. Every selection becomes a cursor right after
    /// its copy of `text`. Typing in a row makes one undo step.
    pub fn insert(&mut self, text: &str) -> Patch {
        self.insert_as(text, EditKind::Typing)
    }

    /// Paste `text` at every selection: as `insert`, but always an undo
    /// step of its own.
    pub fn paste(&mut self, text: &str) -> Patch {
        self.insert_as(text, EditKind::Single)
    }

    /// Close the current undo step: the next edit starts a new one, even
    /// if it is of the same kind. For the application to call on a pause
    /// in typing, a save, or losing focus; the document has no clock.
    pub fn break_group(&mut self) {
        self.open_group = None;
    }

    fn insert_as(&mut self, text: &str, kind: EditKind) -> Patch {
        let patch = Patch::from_edits(&self.text, self.selections.edits(text))
            .expect("edits from the selections fit the text");
        self.change(patch, kind)
    }

    /// Backspace: delete every selection's text, and the char before
    /// every cursor. A cursor at the start deletes nothing; if nothing is
    /// deleted at all, no step is recorded.
    ///
    /// ```text
    /// "ab|c [de]f|"  →  "a|c |"  (two chars and a selection)
    /// ```
    ///
    /// The ranges never overlap: a selection ends on a char boundary, so
    /// not between a cursor and the char before it, and one touching a
    /// cursor has already merged with it. Neighbouring cursors give
    /// touching ranges, which is fine.
    pub fn delete_backward(&mut self) -> Patch {
        self.delete(EditKind::DeleteBackward, |text, pos| Some(text.prev_char_boundary(pos)?..pos))
    }

    /// Delete key: delete every selection's text, and the char after
    /// every cursor. A cursor at the end deletes nothing; if nothing is
    /// deleted at all, no step is recorded.
    pub fn delete_forward(&mut self) -> Patch {
        self.delete(EditKind::DeleteForward, |text, pos| Some(pos..text.next_char_boundary(pos)?))
    }

    /// Delete every selection's text, and for every cursor the range
    /// `around_cursor` gives (none: nothing to delete there).
    fn delete(&mut self, kind: EditKind, around_cursor: impl Fn(&PieceTree, usize) -> Option<Range<usize>>) -> Patch {
        let edits = self.selections.iter().filter_map(|s| {
            let range = if s.is_cursor() { around_cursor(&self.text, s.head)? } else { s.range() };
            Some(Edit::new(range, ""))
        });
        let patch = Patch::from_edits(&self.text, edits).expect("deletes from the selections fit the text");
        self.change(patch, kind)
    }

    /// Take back the last step: the text and the selections return to
    /// how they were before it. Returns the patch applied (the step's
    /// inverse), or `None` if there is nothing to undo.
    pub fn undo(&mut self) -> Option<Patch> {
        self.open_group = None;
        let step = self.history.undo()?;
        self.text.apply(step.inverse()).expect("a step undoes into the text it left");
        self.selections = step.selections_before().clone();
        Some(step.inverse().clone())
    }

    /// Do again the last step undone: the text and the selections return
    /// to how they were after it. Returns the patch applied, or `None`
    /// if there is nothing to redo.
    pub fn redo(&mut self) -> Option<Patch> {
        self.open_group = None;
        let step = self.history.redo()?;
        self.text.apply(step.patch()).expect("a step redoes from the text it started on");
        self.selections = step.selections_after().clone();
        Some(step.patch().clone())
    }

    /// The one way the text changes: the step is made (its inverse read
    /// from the text *before* applying), the text changed, the
    /// selections mapped, the step recorded.
    ///
    /// A patch that changes nothing (typing "" at cursors) is not
    /// recorded: undo would seem to do nothing.
    ///
    /// The step joins the last one if that is still open for edits of
    /// this `kind`; history refuses if the selections don't continue.
    fn change(&mut self, patch: Patch, kind: EditKind) -> Patch {
        if changes_nothing(&patch) {
            return patch;
        }
        let after = self.selections.map(&patch).expect("the selections fit the text");
        let step = Transaction::new(&self.text, patch, self.selections.clone(), after.clone())
            .expect("the patch was made for this text");
        self.text.apply(step.patch()).expect("the patch was made for this text");
        self.selections = after;
        let patch = step.patch().clone();
        if kind != EditKind::Single && self.open_group == Some(kind) {
            self.history.record_merged(step);
        } else {
            self.history.record(step);
        }
        self.open_group = Some(kind);
        patch
    }
}

/// Does `patch` leave every document as it was? Then it has no deletes
/// and no inserts (canonical form: an empty patch or one `Retain`).
fn changes_nothing(patch: &Patch) -> bool {
    patch.ops().all(|op| matches!(op, Operation::Retain(_)))
}

#[cfg(test)]
mod tests;
