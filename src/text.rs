//! Text storage over append-only UTF-8 buffers.
//!
//! For now a piece *table*: a `Vec` of pieces. Later a piece *tree*
//! with byte and line-break metrics for O(log n) lookups, behind the
//! same API.
//!
//! ```text
//! buffers:  [0] "hello world"          (original, never changes)
//!           [1] ","                    (add buffer, only appended to)
//!
//! pieces:   (buf 0, 0..5)              → "hello"
//!           (buf 1, 0..1)              → ","
//!           (buf 0, 5..11)             → " world"
//! ```

use std::fmt;

/// Index of a buffer in `PieceTable::buffers`.
///
/// `u32` rather than `usize`: four billion buffers is plenty, and it
/// keeps the door open to packing pieces smaller later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BufferId(u32);

/// Append-only text storage. Pieces refer to byte offsets in it, so
/// existing bytes must never change: only appending is allowed. (The
/// `String` may reallocate while growing; that's fine, because pieces
/// store offsets, not pointers.)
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
    /// The buffer that inserted text is appended to.
    add: BufferId,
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
        let add = Buffer {
            text: String::new(),
        };
        Self {
            buffers: vec![original, add],
            pieces,
            len: text.len(),
            add: BufferId(1),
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

    /// Insert `text` at byte `offset`.
    ///
    /// The text is appended to the add buffer and a piece pointing to it
    /// is placed at `offset`, splitting the piece there if needed:
    ///
    /// ```text
    /// "hello world", insert "," at 5:
    /// before:  [hello world]
    /// after:   [hello] [,] [ world]
    /// ```
    ///
    /// # Errors
    ///
    /// See [`PositionError`]. On error nothing changes.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), PositionError> {
        let (index, inner) = self.check_position(offset)?;
        if text.is_empty() {
            return Ok(());
        }

        let add = &mut self.buffers[self.add.0 as usize];
        let start = add.text.len();
        add.text.push_str(text);
        let new = Piece {
            buffer: self.add,
            start,
            len: text.len(),
        };
        self.len += text.len();

        if inner == 0 {
            // At a piece boundary. If the piece before ends exactly where
            // the new text landed in the add buffer (typical when typing),
            // just make it longer instead of adding a piece.
            if index > 0 {
                let prev = &mut self.pieces[index - 1];
                if prev.buffer == self.add && prev.start + prev.len == start {
                    prev.len += text.len();
                    return Ok(());
                }
            }
            self.pieces.insert(index, new);
        } else {
            // Inside a piece: split it into left + new + right.
            let piece = self.pieces[index];
            let left = Piece { len: inner, ..piece };
            let right = Piece {
                start: piece.start + inner,
                len: piece.len - inner,
                ..piece
            };
            self.pieces[index] = left;
            self.pieces.insert(index + 1, new);
            self.pieces.insert(index + 2, right);
        }
        Ok(())
    }

    /// Find the piece containing `offset`: its index and the offset
    /// inside it. An offset on a boundary between pieces belongs to the
    /// piece that starts there, so `inner == 0` means "at a boundary".
    /// `offset == len` gives `(pieces.len(), 0)`.
    ///
    /// Requires `offset <= self.len`. O(number of pieces); the tree will
    /// make this O(log n).
    fn locate(&self, offset: usize) -> (usize, usize) {
        let mut piece_start = 0;
        for (index, piece) in self.pieces.iter().enumerate() {
            if offset < piece_start + piece.len {
                return (index, offset - piece_start);
            }
            piece_start += piece.len;
        }
        (self.pieces.len(), 0)
    }

    /// Check that `offset` is a valid position, then `locate` it.
    fn check_position(&self, offset: usize) -> Result<(usize, usize), PositionError> {
        if offset > self.len {
            return Err(PositionError::OutOfBounds {
                offset,
                len: self.len,
            });
        }
        let (index, inner) = self.locate(offset);
        if inner != 0 {
            // Piece boundaries are always char boundaries (invariant),
            // so only offsets inside a piece need checking.
            let piece = &self.pieces[index];
            let buffer = &self.buffers[piece.buffer.0 as usize].text;
            if !buffer.is_char_boundary(piece.start + inner) {
                return Err(PositionError::NotCharBoundary(offset));
            }
        }
        Ok((index, inner))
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

/// An invalid byte offset into a `PieceTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionError {
    /// The offset is past the end of the document.
    OutOfBounds { offset: usize, len: usize },
    /// The offset falls inside a UTF-8 character.
    NotCharBoundary(usize),
}

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { offset, len } => {
                write!(f, "offset {offset} is past the document end ({len})")
            }
            Self::NotCharBoundary(offset) => {
                write!(f, "byte offset {offset} is not a char boundary")
            }
        }
    }
}

impl std::error::Error for PositionError {}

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

    // ---- insert ----

    /// The pieces as strings: shows the table's structure, not just its text.
    fn chunks(table: &PieceTable) -> Vec<&str> {
        table.check_invariants();
        table.chunks().collect()
    }

    #[test]
    fn insert_into_empty_document() {
        let mut table = PieceTable::new();
        table.insert(0, "abc").unwrap();
        assert_eq!(chunks(&table), ["abc"]);
    }

    #[test]
    fn insert_at_start_middle_and_end() {
        let mut table = PieceTable::from_str("hello world");
        table.insert(5, ",").unwrap(); // middle: splits the piece
        assert_eq!(chunks(&table), ["hello", ",", " world"]);
        table.insert(0, "> ").unwrap(); // start
        assert_eq!(chunks(&table), ["> ", "hello", ",", " world"]);
        table.insert(table.len(), "!").unwrap(); // end
        assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);
        assert_eq!(table.len(), 15);
    }

    #[test]
    fn typing_extends_the_last_piece() {
        let mut table = PieceTable::from_str("ab");
        table.insert(1, "x").unwrap();
        table.insert(2, "y").unwrap();
        table.insert(3, "z").unwrap();
        assert_eq!(chunks(&table), ["a", "xyz", "b"]);
    }

    #[test]
    fn typing_elsewhere_makes_a_new_piece() {
        let mut table = PieceTable::from_str("ab");
        table.insert(1, "x").unwrap();
        table.insert(0, "y").unwrap(); // not right after "x"
        assert_eq!(chunks(&table), ["y", "a", "x", "b"]);
    }

    #[test]
    fn insert_next_to_multibyte_chars() {
        let mut table = PieceTable::from_str("é🦀");
        table.insert(2, "|").unwrap(); // between é (0..2) and 🦀 (2..6)
        assert_eq!(chunks(&table), ["é", "|", "🦀"]);
    }

    #[test]
    fn inserting_empty_text_changes_nothing() {
        let mut table = PieceTable::from_str("abc");
        table.insert(1, "").unwrap();
        assert_eq!(chunks(&table), ["abc"]);
    }

    #[test]
    fn insert_out_of_bounds_is_an_error() {
        let mut table = PieceTable::from_str("abc");
        let err = table.insert(4, "x");
        assert_eq!(err, Err(PositionError::OutOfBounds { offset: 4, len: 3 }));
        // The offset is checked even for empty text.
        let err = table.insert(4, "");
        assert_eq!(err, Err(PositionError::OutOfBounds { offset: 4, len: 3 }));
        assert_eq!(chunks(&table), ["abc"]);
    }

    #[test]
    fn insert_inside_a_char_is_an_error() {
        let mut table = PieceTable::from_str("é"); // bytes 0..2
        assert_eq!(table.insert(1, "x"), Err(PositionError::NotCharBoundary(1)));
        assert_eq!(chunks(&table), ["é"]);
    }

    mod props {
        use super::*;
        use proptest::prelude::*;
        use proptest::sample::Index;

        fn text(max: usize) -> impl Strategy<Value = String> {
            prop::collection::vec(any::<char>(), 0..=max).prop_map(String::from_iter)
        }

        proptest! {
            #[test]
            fn from_str_round_trips(text in any::<String>()) {
                let table = PieceTable::from_str(&text);
                table.check_invariants();
                prop_assert_eq!(table.len(), text.len());
                prop_assert_eq!(table.to_string(), text);
            }

            #[test]
            fn inserts_match_string(
                initial in text(20),
                inserts in prop::collection::vec((any::<Index>(), text(5)), 0..20),
            ) {
                let mut model = initial.clone();
                let mut table = PieceTable::from_str(&initial);

                for (index, text) in inserts {
                    // Pick a valid char boundary in the current document.
                    let boundaries: Vec<usize> = model
                        .char_indices()
                        .map(|(i, _)| i)
                        .chain([model.len()])
                        .collect();
                    let offset = *index.get(&boundaries);

                    model.insert_str(offset, &text);
                    table.insert(offset, &text).unwrap();

                    table.check_invariants();
                    prop_assert_eq!(table.len(), model.len());
                    prop_assert_eq!(table.to_string(), model.clone());
                }
            }
        }
    }
}
