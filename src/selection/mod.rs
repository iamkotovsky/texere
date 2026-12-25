//! Multi-cursor selections: `Selection { anchor, head }` and a sorted,
//! non-overlapping `SelectionSet`, mapped through `Patch`.

use std::ops::Range;

use crate::change::{Assoc, Patch};

/// A selected range of the document, or a cursor when it is empty, in
/// byte offsets.
///
/// The two ends have different roles:
///
/// - `anchor`: where the selection started; it stays put while the
///   selection is extended (shift + arrow keys).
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
/// The fields are public: any two offsets make a selection. Whether
/// they fit a document (in bounds, on char boundaries) is up to the
/// document, which knows the text; a selection doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    /// The selection from `anchor` to `head`, in that direction.
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    /// A cursor at `pos`: an empty selection, anchor and head together.
    pub fn cursor(pos: usize) -> Self {
        Self::new(pos, pos)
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
    // No `is_empty` next to it, as clippy asks: an empty selection is a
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

    /// This selection in the document after `patch`, or `None` if it
    /// reaches past the document `patch` was made for.
    ///
    /// Text inserted exactly at an edge stays *outside* the selection: a
    /// selection keeps the text the user chose, and only changes when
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
    /// The direction is kept, unless the selection collapses to a cursor.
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
