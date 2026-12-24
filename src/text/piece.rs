//! A piece: one run of text in a buffer. Shared by the table and the tree.

use std::ops::Range;

use super::buffer::{Buffer, BufferId};

/// A run of text: `len` bytes of buffer `buffer`, starting at `start`,
/// with the number of `\n`s in it.
///
/// `start` and `len` instead of a `Range<usize>`, because `Range` is
/// not `Copy`.
///
/// The line breaks are counted once, when the piece is made, so that
/// summing a node's pieces adds numbers instead of searching each
/// piece's buffer. That count is private: a piece can only be made
/// through the methods below, which keep it right. (A struct literal or
/// `Piece { len, ..piece }` outside this module doesn't compile.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) buffer: BufferId,
    /// `u32` fits in the padding after `buffer`: the piece stays 24
    /// bytes. Four billion line breaks would take a piece over 4 GB.
    line_breaks: u32,
    pub(super) start: usize,
    pub(super) len: usize,
}

// A node holds many pieces: make sure the count really came for free.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Piece>() == 24);

impl Piece {
    /// The piece `start..start + len` of `buffer` (whose id is `id`),
    /// counting its line breaks: O(log n), a binary search.
    pub(super) fn new(id: BufferId, buffer: &Buffer, start: usize, len: usize) -> Self {
        let line_breaks = buffer.newlines_in(start..start + len).len();
        Self {
            buffer: id,
            line_breaks: u32::try_from(line_breaks).expect("over u32::MAX line breaks in a piece"),
            start,
            len,
        }
    }

    /// Append `text` to `buffer` (whose id is `id`) and return the piece
    /// covering it. O(1) besides the append: `append` has just recorded
    /// the text's newlines, so their count is how many it added, with no
    /// search through the buffer as in `new`.
    pub(super) fn append(id: BufferId, buffer: &mut Buffer, text: &str) -> Self {
        let newlines_before = buffer.newlines.len();
        let start = buffer.append(text);
        let line_breaks = buffer.newlines.len() - newlines_before;
        Self {
            buffer: id,
            line_breaks: u32::try_from(line_breaks).expect("over u32::MAX line breaks in a piece"),
            start,
            len: text.len(),
        }
    }

    /// Offset in the buffer just past the piece.
    pub(super) fn end(&self) -> usize {
        self.start + self.len
    }

    /// The number of `\n`s in the piece. O(1).
    pub(super) fn line_breaks(&self) -> usize {
        self.line_breaks as usize
    }

    /// The part `range` of this piece (relative to its start), as a
    /// piece. `buffer` must be the piece's own buffer.
    pub(super) fn slice(&self, buffer: &Buffer, range: Range<usize>) -> Self {
        debug_assert!(range.end <= self.len);
        Self::new(self.buffer, buffer, self.start + range.start, range.len())
    }

    /// The piece cut in two at `at` (relative to its start): one binary
    /// search for the left part, the right part gets the rest.
    pub(super) fn split(&self, buffer: &Buffer, at: usize) -> (Self, Self) {
        let left = self.slice(buffer, 0..at);
        let right = Self {
            line_breaks: self.line_breaks - left.line_breaks,
            start: self.start + at,
            len: self.len - at,
            ..*self
        };
        (left, right)
    }

    /// Make this piece cover `next` too, which must follow it directly in
    /// the same buffer (typing: the new text was appended right after it).
    pub(super) fn extend(&mut self, next: &Piece) {
        debug_assert!(self.buffer == next.buffer && self.end() == next.start);
        self.len += next.len;
        self.line_breaks += next.line_breaks;
    }
}
