//! Multi-cursor selections: `Selection { anchor, head }` and a sorted,
//! non-overlapping `SelectionSet`, mapped through `Patch`.

use std::ops::Range;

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
}

#[cfg(test)]
mod tests;
