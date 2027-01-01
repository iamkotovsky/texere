//! Edit ops: commands that change the text at every region.

use std::borrow::Cow;
use std::fmt;

use super::{sealed, Command, Run};
use crate::change::{Edit, Patch};
use crate::history::Transaction;
use crate::selection::{Region, Regions};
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
    /// The edit this op makes at `site`, or `None` to leave it as it
    /// is.
    #[doc(hidden)]
    fn edit<'s>(&'s self, site: &Site<'_>) -> Option<Edit<'s>>;

    /// Where the regions land: `false` as typing leaves them (mapped
    /// through the patch: a replaced selection collapses after its new
    /// text), `true` selecting each one's new text. A constant of the
    /// type, so `edit_each` compiles one branch-free loop for each op.
    #[doc(hidden)]
    const SELECTS_NEW_TEXT: bool = false;
}

/// One region, as an edit op sees it: what the closure of
/// [`edit_with`] gets.
///
/// `#[non_exhaustive]`: fields and methods may be added without
/// breaking closures that use the ones here.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Site<'a> {
    /// The region, as it was before the command's edits.
    pub region: Region,
    /// Its place in document order, from 0.
    pub index: usize,
    /// How many regions there are: paste splits the clipboard by it.
    pub count: usize,
    /// Whether it is the primary region.
    pub is_primary: bool,
    text: &'a PieceTree,
}

impl<'a> Site<'a> {
    /// The region's text (`""` for a cursor): borrowed when it lies in
    /// one piece. Read only when asked for: paste never reads it.
    pub fn selected(&self) -> Cow<'a, str> {
        self.text.text_in(self.region.range()).expect("a region fits the text")
    }

    /// The whole text, for what lies around the region (the indent of
    /// the line above).
    pub fn text(&self) -> &'a PieceTree {
        self.text
    }
}

impl fmt::Debug for Site<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Not the text: it may be the size of a file.
        f.debug_struct("Site")
            .field("region", &self.region)
            .field("index", &self.index)
            .field("count", &self.count)
            .field("is_primary", &self.is_primary)
            .finish_non_exhaustive()
    }
}

/// Replace every region with `text`; a cursor inserts it and moves
/// past it. Typing and pasting.
///
/// ```
/// use texere::command::insert;
/// use texere::document::Document;
///
/// let mut doc = Document::from_str("ac");
/// let mut caret = doc.cursor(1).unwrap();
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

/// Replace each region's text with what `f` returns for it, or leave
/// it where `f` returns `None`: an edit that depends on the region.
/// Paste with several cursors, case changes, surround, numbering.
///
/// `f` sees one [`Site`] at a time, in document order: the region, its
/// index, how many there are, and its text on demand. It returns a
/// `String` when it builds text, a `&'static str` when it doesn't.
/// The new text replaces the region's whole text, so the edit never
/// leaves its region, and all of them go into one patch: one undo
/// step. Each replaced region then selects its new text, in the same
/// direction, and a cursor lands after it: upper-casing a selection
/// leaves it selected. For typing's landing (a cursor after the new
/// text), add `.then(collapse(End))`.
///
/// `f` runs while the edits are collected, before anything changes:
/// if it panics, the text, history and selection are as they were.
///
/// ```
/// use texere::prelude::*;
///
/// // Paste: one line of the clipboard for each cursor, if the counts
/// // match; all of it at each cursor if not.
/// let clipboard = "one\ntwo";
/// let lines: Vec<&str> = clipboard.lines().collect();
/// let paste = edit_with(move |s: &Site<'_>| {
///     Some(if lines.len() == s.count { lines[s.index] } else { clipboard })
/// });
///
/// let mut doc = Document::from("1: \n2: ");
/// let mut view = doc.selection(Regions::from_regions(Region::cursor(3), [Region::cursor(7)]))?;
/// doc.run(&mut view, &paste)?;
/// assert_eq!(doc.text().to_string(), "1: one\n2: two");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn edit_with<F, T>(f: F) -> EditWith<F>
where
    F: Fn(&Site<'_>) -> Option<T>,
    T: Into<Cow<'static, str>>,
{
    EditWith(f)
}

/// See [`insert`]. `S` is any string: a `&'static str` in a keymap, a
/// `String` built at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insert<S>(pub S);

/// See [`delete`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delete;

/// See [`edit_with`].
#[derive(Clone, Copy)]
#[must_use = "an op does nothing until it is run"]
pub struct EditWith<F>(F);

impl<F> fmt::Debug for EditWith<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EditWith").finish_non_exhaustive() // a closure has no Debug
    }
}

impl<S: AsRef<str>> sealed::Sealed for Insert<S> {}
impl sealed::Sealed for Delete {}
impl<F> sealed::Sealed for EditWith<F> {}

impl<S: AsRef<str>> EditOp for Insert<S> {
    #[inline]
    fn edit<'s>(&'s self, site: &Site<'_>) -> Option<Edit<'s>> {
        Some(Edit::new(site.region.range(), self.0.as_ref()))
    }
}

impl EditOp for Delete {
    #[inline]
    fn edit<'s>(&'s self, site: &Site<'_>) -> Option<Edit<'s>> {
        (!site.region.is_cursor()).then(|| Edit::new(site.region.range(), ""))
    }
}

impl<F, T> EditOp for EditWith<F>
where
    F: Fn(&Site<'_>) -> Option<T>,
    T: Into<Cow<'static, str>>,
{
    const SELECTS_NEW_TEXT: bool = true;

    #[inline]
    fn edit<'s>(&'s self, site: &Site<'_>) -> Option<Edit<'s>> {
        let text: Cow<'static, str> = (self.0)(site)?.into();
        Some(Edit::new(site.region.range(), text))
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

impl<F, T> Command for EditWith<F>
where
    F: Fn(&Site<'_>) -> Option<T>,
    T: Into<Cow<'static, str>>,
{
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
    let (count, primary) = (cx.selection.len(), cx.selection.primary_index());
    // Each region's new length, for placing it on its new text; only
    // kept (and allocated) for an op that does.
    let mut new_lens: Vec<Option<usize>> = Vec::new();
    let edits = cx.selection.iter().enumerate().filter_map(|(index, s)| {
        let site = Site { region: *s, index, count, is_primary: index == primary, text };
        let edit = op.edit(&site);
        if O::SELECTS_NEW_TEXT {
            new_lens.push(edit.as_ref().map(|edit| edit.text.len()));
        }
        let edit = edit?;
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
        None => Regions::placeholder(),
    };
    if O::SELECTS_NEW_TEXT {
        cx.selection.place_replaced(&new_lens);
    } else {
        cx.selection.map_in_place(&patch).expect("the selections fit the text");
    }
    let change = Transaction::new(text, patch, before, Regions::placeholder())
        .expect("the patch was made for this text");
    cx.text.apply(change.patch()).expect("the patch was made for this text");
    cx.step = Some(match cx.step.take() {
        Some(step) => step.merge(&change).expect("the change follows the step"),
        None => change,
    });
}
