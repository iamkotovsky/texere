//! The regions of a selection: `Regions`, one or more `Region`s
//! (`{ anchor, head, goal }`), sorted and never overlapping, one of them
//! primary; both are mapped through `Patch` (ADR 23).

mod regions;

pub use regions::Regions;

use std::ops::Range;

use crate::change::{Assoc, Patch};

/// A selected range of the document, or a cursor when it is empty, in
/// byte offsets.
///
/// The two ends have different roles:
///
/// - `anchor`: where the region started; it stays put while the
///   region is extended (shift + arrow keys).
/// - `head`: the end that moves, where the caret is drawn.
///
/// ```text
/// "hello world"
///   { anchor: 2, head: 7 }   he[llo w]orld   caret at 7 (forward)
///   { anchor: 7, head: 2 }   he[llo w]orld   caret at 2 (backward)
///   { anchor: 4, head: 4 }   hell|o world    a cursor
/// ```
///
/// Both cover the same text, but extending them goes different ways:
/// shift + left shrinks the forward one and grows the backward one.
///
/// The fields are public: any two offsets make a region. Whether
/// they fit a document (in bounds, on char boundaries) is up to the
/// document, which knows the text; a region doesn't.
///
/// # The goal column
///
/// Moving up and down keeps a cursor in the column it *wanted*, not the
/// one a short line pushed it to:
///
/// ```text
/// "a long line|"     ↓   "short|"     ↓   "another long| line"
///  column 11              column 5         column 11 again
/// ```
///
/// That column is `goal`, set by the first vertical move and kept by
/// the next ones. It is an intention, not a place in the text, so
/// nothing can map it: every edit forgets it (a mapped region has
/// none), so does a merge (two cursors that ran into each other have no
/// one goal), and so does any region built anew (a click, a move left
/// or right). It is part of `==`: a cursor with a goal moves differently
/// from one without.
///
/// The fields can be read and set, but outside texere a region is made
/// with [`cursor`](Self::cursor), [`new`](Self::new) and
/// [`with_goal`](Self::with_goal): `#[non_exhaustive]`, so a field added
/// later breaks no one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Region {
    /// The end that stays when the head moves, in bytes.
    pub anchor: usize,
    /// The end that moves, where the cursor is drawn, in bytes.
    pub head: usize,
    /// The column vertical movement aims for; `None` when no vertical
    /// movement is going on. Counted in chars from the line start.
    pub goal: Option<usize>,
}

impl Region {
    /// The region from `anchor` to `head`, in that direction.
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal: None }
    }

    /// A cursor at `pos`: an empty region, anchor and head together.
    pub fn cursor(pos: usize) -> Self {
        Self::new(pos, pos)
    }

    /// This region aiming for column `goal` when moving up and down.
    #[must_use = "returns a new region; the old one is unchanged"]
    pub fn with_goal(self, goal: usize) -> Self {
        Self { goal: Some(goal), ..self }
    }

    /// The left end, whichever of anchor and head it is.
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// The right end, whichever of anchor and head it is.
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// The selected bytes, `start()..end()`: what typing replaces.
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// The number of selected bytes; 0 for a cursor.
    // No `is_empty` next to it, as clippy asks: an empty region is a
    // cursor, and `is_cursor` says so in the editor's words.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.end() - self.start()
    }

    /// Is this a cursor (nothing selected)?
    pub fn is_cursor(&self) -> bool {
        self.anchor == self.head
    }

    /// Does the head come before the anchor (caret at the left end)? A
    /// cursor is not backward.
    pub fn is_backward(&self) -> bool {
        self.head < self.anchor
    }

    /// This region in the document after `patch`, or `None` if it
    /// reaches past the document `patch` was made for.
    ///
    /// Text inserted exactly at an edge stays *outside* the region: a
    /// region keeps the text the user chose, and only changes when
    /// that text changes. So the start maps `After` the insert and the
    /// end `Before` it. A cursor maps `After`, so it moves past text
    /// typed at it.
    ///
    /// ```text
    /// "hello world", he[llo] world (2..5)
    ///   insert "X" at 2:           heX[llo] world   3..6
    ///   insert "X" at 5:           he[llo]X world   2..5
    ///   insert "X" at 3:           he[lXlo] world   2..6   (inside: grows)
    ///   type "x" over "llo":       hex| world       cursor at 3
    /// ```
    ///
    /// Typing over a selection needs no special case: the patch is
    /// `Retain(2) Insert("x") Delete(3)` (an insert comes before the
    /// delete next to it), the start sticks after the "x", and the end,
    /// at the end of deleted text, lands after the replacement too. The
    /// ends can never cross: an insert only moves positions at or after
    /// it, and deleted text collapses onto one point.
    ///
    /// The direction is kept, unless the region collapses to a cursor.
    #[must_use = "returns the mapped region; the old one is unchanged"]
    pub fn map(&self, patch: &Patch) -> Option<Self> {
        if self.is_cursor() {
            return patch.map_pos(self.head, Assoc::After).map(Self::cursor);
        }
        let start = patch.map_pos(self.start(), Assoc::After)?;
        let end = patch.map_pos(self.end(), Assoc::Before)?;
        debug_assert!(start <= end, "mapped ends crossed: {start} > {end}");
        Some(if self.is_backward() {
            Self::new(end, start)
        } else {
            Self::new(start, end)
        })
    }
}

#[cfg(test)]
mod tests;
