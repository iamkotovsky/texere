//! Append-only storage for text that pieces point into.

use std::ops::Range;

/// Index of a buffer in a text structure's buffer list.
///
/// `u32` rather than `usize`: four billion buffers is plenty, and it
/// keeps the door open to packing pieces smaller later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct BufferId(u32);

impl BufferId {
    /// The id of the buffer at `index` in a buffer list.
    pub(super) fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("more than u32::MAX buffers"))
    }

    /// The position of this buffer in its buffer list.
    pub(super) fn index(self) -> usize {
        self.0 as usize
    }
}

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

    /// An empty buffer with room for `capacity` bytes, for text about to be
    /// appended piece by piece (see `PieceTree::compact`).
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Buffer {
            text: String::with_capacity(capacity),
            newlines: Vec::new(),
        }
    }

    /// Append `text` and return the offset where it starts. The only way
    /// to change a buffer, which keeps it append-only.
    ///
    /// The `\n`s are found with `memchr`, which checks many bytes at once
    /// (SIMD). `\n` is a single byte that never occurs inside a multi-byte
    /// UTF-8 char, so searching bytes finds exactly the line breaks.
    pub(super) fn append(&mut self, text: &str) -> usize {
        let start = self.text.len();
        self.newlines
            .extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|i| start + i));
        self.text.push_str(text);
        start
    }

    /// The offset of the `k`-th `\n` (counting from 0) at or after `start`,
    /// if there is one. One binary search, for where the `\n`s after
    /// `start` begin; `newlines_in` needs two, one per end of its range.
    pub(super) fn nth_newline_from(&self, start: usize, k: usize) -> Option<usize> {
        let first = self.newlines.partition_point(|&n| n < start);
        self.newlines.get(first + k).copied()
    }

    /// Offsets of the `\n`s inside `range` of the text, ascending.
    /// O(log n): the result borrows a part of `newlines`.
    pub(super) fn newlines_in(&self, range: Range<usize>) -> &[usize] {
        // How many newlines lie before `pos`?
        let before = |pos: usize| self.newlines.partition_point(|&n| n < pos);
        &self.newlines[before(range.start)..before(range.end)]
    }
}
