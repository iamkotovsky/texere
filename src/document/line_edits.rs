//! Changes as lines and columns: what a language server's incremental
//! sync and tree-sitter's `InputEdit` take.

use std::borrow::Cow;
use std::ops::Range;

use crate::change::{Operation, Patch};
use crate::text::{PieceTree, Position, Unit};

/// One edit of a change, in lines and columns, in the text as it was
/// just before this edit: after the edits before it in the same list,
/// before the ones after it. A language server's
/// `TextDocumentContentChangeEvent` is `start`..`old_end` and `text`;
/// tree-sitter's `InputEdit` is `range.start`, `range.end`,
/// `range.start + text.len()` and the three positions, in
/// [`Unit::Bytes`].
///
/// Made by [`Document::line_edits_since`](crate::document::Document::line_edits_since).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LineEdit<'a> {
    /// The bytes replaced.
    pub range: Range<usize>,
    /// Where they started.
    pub start: Position,
    /// Where they ended, before the edit.
    pub old_end: Position,
    /// Where the new text ends, after it.
    pub new_end: Position,
    /// The new text.
    pub text: Cow<'a, str>,
}

impl LineEdit<'_> {
    /// The same edit, owning its text.
    pub fn into_owned(self) -> LineEdit<'static> {
        LineEdit { text: Cow::Owned(self.text.into_owned()), ..self }
    }
}

/// The inverse of `patch`, from the text it deleted (what the change
/// log keeps): a `Retain` stays, a `Delete(n)` inserts the next `n`
/// bytes of `deleted`, an `Insert` deletes.
pub(crate) fn rebuild_inverse(patch: &Patch, deleted: &str) -> Patch {
    let mut inverse = Patch::new();
    let mut taken = 0;
    for op in patch.ops() {
        match op {
            Operation::Retain(n) => inverse.retain(n),
            Operation::Delete(n) => {
                inverse.insert(&deleted[taken..taken + n]);
                taken += n;
            }
            Operation::Insert(text) => inverse.delete(text.len()),
        }
    }
    debug_assert_eq!(taken, deleted.len(), "the deleted text fits the patch");
    inverse
}

/// The edits of `patch`, which led to `text` and deleted `deleted`, in
/// lines and columns counted in `unit`.
///
/// Each start comes from `text`, the text after all of them: what lies
/// before an edit's start is, once the edits before it are made, the
/// same as what lies before the same offset in `text` (the edits before
/// it are in both, the ones after it touch neither). The ends are the
/// start moved over the deleted and the new text.
pub(crate) fn edits_of<'a>(text: &PieceTree, patch: &'a Patch, deleted: &'a str, unit: Unit) -> Vec<LineEdit<'a>> {
    let mut edits = Vec::new();
    let mut now = 0; // the offset in `text`, and in the text the edits so far left
    let mut taken = 0; // bytes of `deleted` used
    // The edit being read: a run of inserts and deletes between retains.
    let mut inserted: Option<Cow<'a, str>> = None;
    let mut removed = 0;
    let mut flush = |inserted: &mut Option<Cow<'a, str>>, removed: &mut usize, now: &mut usize| {
        if inserted.is_none() && *removed == 0 {
            return;
        }
        let new_text = inserted.take().unwrap_or(Cow::Borrowed(""));
        let old_text = &deleted[taken..taken + *removed];
        taken += *removed;
        let start = text.position(*now, unit).expect("an edit starts on a char boundary of the text");
        edits.push(LineEdit {
            range: *now..*now + *removed,
            start,
            old_end: moved(start, old_text, unit),
            new_end: moved(start, &new_text, unit),
            text: new_text,
        });
        *now += edits.last().map_or(0, |edit| edit.text.len());
        *removed = 0;
    };
    for op in patch.ops() {
        match op {
            Operation::Retain(n) => {
                flush(&mut inserted, &mut removed, &mut now);
                now += n;
            }
            Operation::Delete(n) => removed += n,
            Operation::Insert(s) => {
                inserted = Some(match inserted.take() {
                    None => Cow::Borrowed(s),
                    Some(before) => Cow::Owned(before.into_owned() + s),
                });
            }
        }
    }
    flush(&mut inserted, &mut removed, &mut now);
    edits
}

/// `start` moved over `s`: down a line at each `\n`, and along by the
/// length in `unit` of what follows the last one.
fn moved(start: Position, s: &str, unit: Unit) -> Position {
    match s.rfind('\n') {
        Some(last) => Position::new(start.line + s.matches('\n').count(), unit.measure(&s[last + 1..])),
        None => Position::new(start.line, start.column + unit.measure(s)),
    }
}
