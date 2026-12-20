//! Text storage over append-only UTF-8 buffers.
//!
//! For now a piece *table*: a `Vec` of pieces. Later a piece *tree*
//! with byte and line-break metrics for O(log n) lookups, behind the
//! same API.
//!
//! ```text
//! buffers:  [0] "hello world"          (original, never changes)
//!
//! pieces:   (buf 0, 0..11)             → "hello world"
//! ```

use std::fmt;

/// Index of a buffer in `PieceTable::buffers`.
///
/// `u32` rather than `usize`: four billion buffers is plenty, and it
/// keeps the door open to packing pieces smaller later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BufferId(u32);

/// Append-only text storage. Pieces point into it, so existing bytes
/// must never change or move: only appending is allowed.
#[derive(Debug)]
struct Buffer {
    text: String,
}

/// A run of text: `len` bytes of buffer `buffer`, starting at `start`.
///
/// `start` and `len` instead of a `Range<usize>`, because `Range` is
/// not `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    buffer: BufferId,
    start: usize,
    len: usize,
}

/// A document as a sequence of pieces.
///
/// Invariants:
/// - no empty pieces,
/// - every piece lies inside its buffer and starts and ends on char
///   boundaries (so every piece is valid UTF-8),
/// - `len` is the sum of all piece lengths.
#[derive(Debug)]
pub struct PieceTable {
    buffers: Vec<Buffer>,
    pieces: Vec<Piece>,
    len: usize,
}

impl PieceTable {
    /// An empty document.
    pub fn new() -> Self {
        Self::from_str("")
    }

    /// A document holding `text`, which becomes the original buffer.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        let original = Buffer { text: text.into() };
        let pieces = if text.is_empty() {
            Vec::new() // no empty pieces
        } else {
            vec![Piece {
                buffer: BufferId(0),
                start: 0,
                len: text.len(),
            }]
        };
        Self {
            buffers: vec![original],
            pieces,
            len: text.len(),
        }
    }

    /// Length of the document in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The document's text as `&str` chunks, one per piece, in order.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().map(|piece| self.piece_text(piece))
    }

    fn piece_text(&self, piece: &Piece) -> &str {
        let buffer = &self.buffers[piece.buffer.0 as usize];
        &buffer.text[piece.start..piece.start + piece.len]
    }

    /// Panics if an invariant is broken. For tests.
    #[cfg(test)]
    fn check_invariants(&self) {
        let mut total = 0;
        for piece in &self.pieces {
            assert!(piece.len > 0, "empty piece {piece:?}");
            let buffer = &self.buffers[piece.buffer.0 as usize].text;
            let end = piece.start + piece.len;
            assert!(end <= buffer.len(), "piece {piece:?} past buffer end");
            assert!(buffer.is_char_boundary(piece.start), "{piece:?} start");
            assert!(buffer.is_char_boundary(end), "{piece:?} end");
            total += piece.len;
        }
        assert_eq!(total, self.len, "len out of sync with pieces");
    }
}

impl Default for PieceTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Writes the whole document, chunk by chunk. Also gives `to_string()`.
impl fmt::Display for PieceTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_document() {
        let table = PieceTable::new();
        table.check_invariants();
        assert!(table.is_empty());
        assert_eq!(table.len(), 0);
        assert_eq!(table.chunks().count(), 0);
        assert_eq!(table.to_string(), "");
    }

    #[test]
    fn from_str_is_one_piece() {
        let table = PieceTable::from_str("hello world");
        table.check_invariants();
        assert_eq!(table.len(), 11);
        assert_eq!(table.chunks().collect::<Vec<_>>(), ["hello world"]);
        assert_eq!(table.to_string(), "hello world");
    }

    #[test]
    fn multibyte_text() {
        let table = PieceTable::from_str("aé🦀\r\n");
        table.check_invariants();
        assert_eq!(table.len(), 1 + 2 + 4 + 2);
        assert_eq!(table.to_string(), "aé🦀\r\n");
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn from_str_round_trips(text in any::<String>()) {
                let table = PieceTable::from_str(&text);
                table.check_invariants();
                prop_assert_eq!(table.len(), text.len());
                prop_assert_eq!(table.to_string(), text);
            }
        }
    }
}
