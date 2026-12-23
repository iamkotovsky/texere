//! A piece: one run of text in a buffer. Shared by the table and the tree.

use super::buffer::BufferId;

/// A run of text: `len` bytes of buffer `buffer`, starting at `start`.
///
/// `start` and `len` instead of a `Range<usize>`, because `Range` is
/// not `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) buffer: BufferId,
    pub(super) start: usize,
    pub(super) len: usize,
}

impl Piece {
    /// Offset in the buffer just past the piece.
    pub(super) fn end(&self) -> usize {
        self.start + self.len
    }
}
