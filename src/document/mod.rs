//! The editor-facing API: text, selections and history tied together.

use std::ops::Range;

use crate::change::{Edit, Patch};
use crate::command::{Command, Run, Step};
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
/// so every change goes through one place (`change`): it maps the
/// selections, makes the undo step (reading the inverse from the text
/// before it changes), applies the patch to the text and records the
/// step. Undo and redo apply a recorded step the same way.
///
/// Commands never fail: they build their edits from the selections,
/// which the document keeps valid. A failure inside would be a bug in
/// texere, so it panics (see "Errors" in docs/architecture.md).
///
/// Every command returns the patch it applied, for whoever else follows
/// the text (a language server, syntax highlighting, the view).
///
/// # Undo steps
///
/// Edits of the same kind in a row make one undo step: typing a word,
/// pressing Backspace several times. A new step starts
///
/// - when the kind changes, or the cursor moved elsewhere in between
///   (history checks that the selections continue),
/// - at a word boundary: typing whitespace after something else, so
///   "hello world" undoes as "hello" and " world",
/// - after [`MAX_GROUP_EDITS`] edits, so holding a key down still makes
///   steps of bounded size,
/// - after undo or redo, and when the application calls
///   [`break_group`](Self::break_group) (on a pause, a save, losing
///   focus).
///
/// A paste is always a step of its own.
///
/// Bounding steps matters for speed too: every edit merged into a step
/// composes the whole step again, so its cost grows with the step.
#[derive(Debug, Default)]
pub struct Document {
    text: PieceTree,
    selections: SelectionSet,
    history: History,
    /// The kind of the last edit while its undo step is still open for
    /// more of the same; `None` once it is closed.
    open_group: Option<EditKind>,
    /// How many edits the open undo step holds.
    group_edits: usize,
    /// Did the last typed text end with whitespace? Typing whitespace
    /// after something else starts a new word, and a new undo step.
    typed_whitespace: bool,
}

/// The most edits one undo step holds. No longer for speed: history
/// joins an edit in O(1) and composes the group once (see "Lazy groups"
/// in docs/benchmarks.md). It keeps the document's own grouping as it
/// was until commands decide their steps (`Step::Join`, ADR 16); word
/// boundaries close steps long before this.
pub const MAX_GROUP_EDITS: usize = 100;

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
    /// the end, inside a char → its start. Selections that collide after
    /// snapping merge.
    pub fn set_selections(&mut self, selections: SelectionSet) {
        self.selections = selections.transform(|s| self.clip(s));
    }

    /// Run `command` on every selection: `doc.run(go(Right).over(…))`.
    /// A stored command runs by reference, `doc.run(&command)`. See
    /// [`command`](crate::command).
    ///
    /// A command that changes the text is one undo step, however many
    /// edits it makes, and returns its patch, for whatever follows the
    /// text. One that doesn't (a motion) returns `None` and leaves history
    /// alone; an open undo step closes when the next edit doesn't continue
    /// where the cursors were (as with `move_left`).
    ///
    /// The step is new unless the command asks to join the last one
    /// ([`Command::step`]).
    pub fn run(&mut self, command: impl Command) -> Option<Patch> {
        let mut cx = Run { text: &mut self.text, selections: &mut self.selections, step: None, before: None, join: Step::New };
        command.run(&mut cx);
        let join = cx.join;
        let mut step = cx.step?;
        // Where the selections are now, after the ops that followed the edits.
        step.set_selections_after(self.selections.clone());
        let patch = step.patch().clone();
        match join {
            Step::New => self.history.record(step),
            Step::Join => {
                self.history.record_merged(step); // or a new step, if it can't join
            }
        }
        self.break_group();
        Some(patch)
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

    /// The up arrow. Every cursor moves to the line above, into the
    /// column it aims for (its goal), or the line end if that line is
    /// shorter; on the first line it goes to the start of the text. A
    /// selection collapses and moves from its start.
    ///
    /// The first vertical move sets the goal to the current column; the
    /// next ones keep it, so a cursor passing a short line comes back to
    /// its column on a longer one:
    ///
    /// ```text
    /// "a long line|"     ↓   "short|"     ↓   "another long| line"
    /// ```
    ///
    /// With `extend` (shift+up) the head moves and the anchor stays.
    ///
    /// Columns are counted in chars for now: right for plain text, not
    /// for tabs or wide chars. Lines are text lines: moving through
    /// soft-wrapped rows needs the layout, which only the view knows.
    pub fn move_up(&mut self, extend: bool) {
        self.move_vertically(extend, true);
    }

    /// The down arrow: as `move_up`, to the line below; on the last line
    /// a cursor goes to the end of the text, and a selection collapses
    /// and moves from its end.
    pub fn move_down(&mut self, extend: bool) {
        self.move_vertically(extend, false);
    }

    fn move_vertically(&mut self, extend: bool, up: bool) {
        self.selections = self.selections.transform(|s| {
            let from = if extend || s.is_cursor() {
                s.head
            } else if up {
                s.start()
            } else {
                s.end()
            };
            let (line, column) = self.line_and_column(from);
            // The goal belongs to the head; moving from the other end
            // starts afresh.
            let goal = s.goal.filter(|_| from == s.head).unwrap_or(column);
            let target = match (up, line.checked_sub(1)) {
                (true, Some(above)) => self.offset_at_column(above, goal),
                (true, None) => 0,
                (false, _) if line + 1 < self.text.line_count() => self.offset_at_column(line + 1, goal),
                (false, _) => self.text.len(),
            };
            let anchor = if extend { s.anchor } else { target };
            Selection::new(anchor, target).with_goal(goal)
        });
    }

    /// Home: every head to the start of its line. Without `extend` a
    /// selection becomes a cursor there; with it (shift+Home) the anchor
    /// stays and the line's beginning gets selected.
    ///
    /// Plain, not "smart": it always goes to column 0, not first to the
    /// first non-blank char as code editors do; that belongs with word
    /// movement, which needs a definition of blank and word chars.
    pub fn move_line_start(&mut self, extend: bool) {
        self.jump_heads(extend, |doc, head| doc.line_range_at(head).start);
    }

    /// End: every head to the end of its line, before its `\n`. As
    /// `move_line_start` otherwise.
    pub fn move_line_end(&mut self, extend: bool) {
        self.jump_heads(extend, |doc, head| doc.line_range_at(head).end);
    }

    /// ctrl+Home: every head to the start of the text (so all cursors
    /// meet and merge, unless `extend` keeps their anchors apart).
    pub fn move_text_start(&mut self, extend: bool) {
        self.jump_heads(extend, |_, _| 0);
    }

    /// ctrl+End: every head to the end of the text.
    pub fn move_text_end(&mut self, extend: bool) {
        self.jump_heads(extend, |doc, _| doc.text.len());
    }

    /// Move every head to `target(head)`; the anchor stays with `extend`,
    /// else it goes along (a cursor). Selections collapse at the target,
    /// not at one of their ends: Home and End aim for a place, unlike the
    /// arrows.
    fn jump_heads(&mut self, extend: bool, target: impl Fn(&Self, usize) -> usize) {
        self.selections = self.selections.transform(|s| {
            let head = target(self, s.head);
            Selection::new(if extend { s.anchor } else { head }, head)
        });
    }

    /// The line of `offset` (a valid position) and its column there, in
    /// chars from the line start.
    ///
    /// With `offset_at_column`, the one place that knows what a column
    /// is: counting display cells instead (tab width, wide chars) would
    /// change only these two.
    fn line_and_column(&self, offset: usize) -> (usize, usize) {
        let line = self.text.line_of(offset).expect("selections fit the text");
        let line_start = self.text.line_start(line).expect("the line of an offset exists");
        let chars = self.text.chunks_in(line_start..offset).expect("a range in the text");
        (line, chars.map(|chunk| chunk.chars().count()).sum())
    }

    /// The offset of char `column` on `line` (an existing line), or the
    /// line's end if it is shorter. Walks from the line start and stops
    /// at the column or the line's `\n`, so the line end isn't looked up.
    fn offset_at_column(&self, line: usize, column: usize) -> usize {
        let start = self.text.line_start(line).expect("the line exists");
        let mut offset = start;
        let mut chars_left = column;
        let rest = self.text.chunks_in(start..self.text.len()).expect("a range in the text");
        for chunk in rest {
            for c in chunk.chars() {
                if chars_left == 0 || c == '\n' {
                    return offset;
                }
                chars_left -= 1;
                offset += c.len_utf8();
            }
        }
        offset
    }

    /// Where `line` (an existing line) starts and ends, without its `\n`.
    fn line_range(&self, line: usize) -> Range<usize> {
        self.text.line_range(line).expect("the line exists")
    }

    /// The range of the line `offset` (a valid position) is on.
    fn line_range_at(&self, offset: usize) -> Range<usize> {
        self.line_range(self.text.line_of(offset).expect("selections fit the text"))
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

    /// Mark the text as saved, for the application to call after writing
    /// it out. Closes the open undo step, so that undo comes back to
    /// exactly what was saved.
    pub fn mark_saved(&mut self) {
        self.break_group();
        self.history.mark_saved();
    }

    /// Has the text changed since it was last saved (or opened)? Undoing
    /// back to the saved text makes it unmodified again.
    pub fn is_modified(&self) -> bool {
        !self.history.is_saved()
    }

    /// Close the current undo step: the next edit starts a new one, even
    /// if it is of the same kind. For the application to call on a pause
    /// in typing, a save, or losing focus; the document has no clock.
    pub fn break_group(&mut self) {
        self.open_group = None;
    }

    fn insert_as(&mut self, text: &str, kind: EditKind) -> Patch {
        if kind == EditKind::Typing && !text.is_empty() {
            if text.starts_with(char::is_whitespace) && !self.typed_whitespace {
                self.break_group(); // a word ended
            }
            self.typed_whitespace = text.ends_with(char::is_whitespace);
        }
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
        if patch.is_identity() {
            return patch;
        }
        let after = self.selections.map(&patch).expect("the selections fit the text");
        let step = Transaction::new(&self.text, patch, self.selections.clone(), after.clone())
            .expect("the patch was made for this text");
        self.text.apply(step.patch()).expect("the patch was made for this text");
        self.selections = after;
        let patch = step.patch().clone();
        let open = kind != EditKind::Single
            && self.open_group == Some(kind)
            && self.group_edits < MAX_GROUP_EDITS;
        // `record_merged` records a new step itself if it can't merge.
        let merged = if open {
            self.history.record_merged(step)
        } else {
            self.history.record(step);
            false
        };
        self.group_edits = if merged { self.group_edits + 1 } else { 1 };
        self.open_group = Some(kind);
        patch
    }
}

#[cfg(test)]
mod tests;
