//! Edit ops: commands that change the text at every region.

use super::{sealed, Command, Run};
use crate::change::{Edit, Patch};
use crate::history::Transaction;
use crate::selection::{Region, Selection};
use crate::text::PieceTree;

/// An op that changes the text: at most one [`Edit`] per region, all
/// applied as one patch, the regions mapped through it.
///
/// An edit stays inside its own region (a cursor: at it), so the
/// edits of all regions never overlap: regions are sorted and
/// apart. An edit that reaches further (Backspace deletes the char
/// *before* a cursor) is a motion first and the edit after it: select,
/// then act.
pub trait EditOp: Command {
    /// The edit this op makes at `region` in `text`, or `None` to
    /// leave it as it is.
    #[doc(hidden)]
    fn edit<'s>(&'s self, text: &PieceTree, region: &Region) -> Option<Edit<'s>>;
}

/// Replace every region with `text`; a cursor inserts it and moves
/// past it. Typing and pasting.
///
/// ```
/// use texere::command::insert;
/// use texere::document::Document;
/// use texere::selection::Selection;
///
/// let mut doc = Document::from_str("ac");
/// let mut caret = doc.track(Selection::cursor(1)).unwrap();
/// doc.run(&mut caret, insert("b")).unwrap();
/// assert_eq!(doc.text().to_string(), "abc");
/// assert_eq!(doc.current(&mut caret).unwrap().primary().head, 2);
/// ```
pub fn insert<S: AsRef<str>>(text: S) -> Insert<S> {
    Insert(text)
}

/// Delete every region's text; cursors delete nothing (for the char
/// beside one, extend it first: `go(Left).extend()`, then delete).
pub fn delete() -> Delete {
    Delete
}

/// See [`insert`]. `S` is any string: a `&'static str` in a keymap, a
/// `String` built at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insert<S>(pub S);

/// See [`delete`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delete;

impl<S: AsRef<str>> sealed::Sealed for Insert<S> {}
impl sealed::Sealed for Delete {}

impl<S: AsRef<str>> EditOp for Insert<S> {
    #[inline]
    fn edit<'s>(&'s self, _text: &PieceTree, region: &Region) -> Option<Edit<'s>> {
        Some(Edit::new(region.range(), self.0.as_ref()))
    }
}

impl EditOp for Delete {
    #[inline]
    fn edit<'s>(&'s self, _text: &PieceTree, region: &Region) -> Option<Edit<'s>> {
        (!region.is_cursor()).then(|| Edit::new(region.range(), ""))
    }
}

impl<S: AsRef<str>> Command for Insert<S> {
    fn edits(&self) -> bool {
        true
    }

    fn run(&self, cx: &mut Run<'_>) {
        edit_each(self, cx);
    }
}

impl Command for Delete {
    fn edits(&self) -> bool {
        true
    }

    fn run(&self, cx: &mut Run<'_>) {
        edit_each(self, cx);
    }
}

/// `Command::run` for an edit op: every region's edit as one patch,
/// its inverse read before applying it (ADR 7), the regions mapped
/// through it, and the change added to the command's step. No edit at
/// all: nothing happens, not even a step.
///
/// Never inlined, for the same reason as `run_each`: one compiled loop
/// per op, whoever runs it.
#[inline(never)]
fn edit_each<O: EditOp + ?Sized>(op: &O, cx: &mut Run<'_>) {
    let text: &PieceTree = cx.text;
    let edits = cx.selection.iter().filter_map(|s| {
        let edit = op.edit(text, s)?;
        debug_assert!(
            s.start() <= edit.range.start && edit.range.end <= s.end(),
            "an edit op left its region: {:?} outside {:?}",
            edit.range,
            s.range()
        );
        Some(edit)
    });
    let patch = Patch::from_edits(text, edits).expect("edits inside the selections fit the text");
    if patch.is_identity() {
        return;
    }
    // Before: what the command started with: kept by an earlier op, or
    // copied now for the command's first change; a later change joins
    // the step, which ignores its before (`Transaction::merge`). After:
    // a placeholder, set when the command ends (`Document::run`), since
    // later ops may still move the selection.
    let before = match cx.before.take() {
        Some(before) => before,
        None if cx.step.is_none() => cx.selection.clone(),
        None => Selection::placeholder(),
    };
    cx.selection.map_in_place(&patch).expect("the selections fit the text");
    let change = Transaction::new(text, patch, before, Selection::placeholder())
        .expect("the patch was made for this text");
    cx.text.apply(change.patch()).expect("the patch was made for this text");
    cx.step = Some(match cx.step.take() {
        Some(step) => step.merge(&change).expect("the change follows the step"),
        None => change,
    });
}
