//! Append-only storage for text that pieces point into.

use std::ops::Range;

/// Index of a buffer in a `PieceTable`'s buffer list.
///
/// `u32` rather than `usize`: four billion buffers is plenty, and it
/// keeps the door open to packing pieces smaller later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct BufferId(pub(super) u32);

/// Append-only text storage. Pieces refer to byte offsets in it, so
/// existing bytes must never change: only appending is allowed. (The
/// `String` may reallocate while growing; that's fine, because pieces
/// store offsets, not pointers.)
#[derive(Debug)]
pub(super) struct Buffer {
    pub(super) text: String,
    /// Byte offsets of every `\n` in `text`, ascending. Kept in step with
    /// `text` by `append`, so counting line breaks in any part of the
    /// buffer is a binary search instead of a scan.
    pub(super) newlines: Vec<usize>,
}

impl Buffer {
    pub(super) fn new(text: &str) -> Self {
        let mut buffer = Buffer {
            text: String::new(),
            newlines: Vec::new(),
        };
        buffer.append(text);
        buffer
    }

    /// Append `text` and return the offset where it starts. The only way
    /// to change a buffer, which keeps it append-only.
    pub(super) fn append(&mut self, text: &str) -> usize {
        let start = self.text.len();
        self.newlines
            .extend(text.match_indices('\n').map(|(i, _)| start + i));
        self.text.push_str(text);
        start
    }

    /// Offsets of the `\n`s inside `range` of the text, ascending.
    /// O(log n): the result borrows a part of `newlines`.
    pub(super) fn newlines_in(&self, range: Range<usize>) -> &[usize] {
        // How many newlines lie before `pos`?
        let before = |pos: usize| self.newlines.partition_point(|&n| n < pos);
        &self.newlines[before(range.start)..before(range.end)]
    }
}
