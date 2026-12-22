//! Text storage over append-only UTF-8 buffers.
//!
//! For now a piece *table*: a `Vec` of pieces. Later a piece *tree*
//! with byte and line-break metrics for O(log n) lookups, behind the
//! same API.
//!
//! ```text
//! buffers:  [0] "hello world"          (original, never changes)
//!           [1] ","                    (add buffer of lane 0, only appended to)
//!
//! pieces:   (buf 0, 0..5)              → "hello"
//!           (buf 1, 0..1)              → ","
//!           (buf 0, 5..11)             → " world"
//! ```

use std::fmt;
use std::ops::Range;

use crate::change::{ApplyError, Changes, Operation};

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
    /// Byte offsets of every `\n` in `text`, ascending. Kept in step with
    /// `text` by `append`, so counting line breaks in any part of the
    /// buffer is a binary search instead of a scan.
    newlines: Vec<usize>,
}

impl Buffer {
    fn new(text: &str) -> Self {
        let mut buffer = Buffer {
            text: String::new(),
            newlines: Vec::new(),
        };
        buffer.append(text);
        buffer
    }

    /// Append `text` and return the offset where it starts. The only way
    /// to change a buffer, which keeps it append-only.
    fn append(&mut self, text: &str) -> usize {
        let start = self.text.len();
        self.newlines
            .extend(text.match_indices('\n').map(|(i, _)| start + i));
        self.text.push_str(text);
        start
    }

    /// Offsets of the `\n`s inside `range` of the text, ascending.
    /// O(log n): the result borrows a part of `newlines`.
    fn newlines_in(&self, range: Range<usize>) -> &[usize] {
        // How many newlines lie before `pos`?
        let before = |pos: usize| self.newlines.partition_point(|&n| n < pos);
        &self.newlines[before(range.start)..before(range.end)]
    }
}

/// Which way `clip` snaps a position that falls inside a char.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bias {
    /// Snap to the start of the char.
    Left,
    /// Snap to the end of the char.
    Right,
}

/// A position as line and column, both 0-based.
///
/// The column is in **bytes** from the line start. Ordering compares
/// the line first, then the column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: usize,
    pub byte_col: usize,
}

impl Point {
    pub fn new(line: usize, byte_col: usize) -> Self {
        Self { line, byte_col }
    }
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

/// A range located in the piece list: the start is `start_inner` bytes
/// into piece `first`, the end is `end_inner` bytes into piece `last`
/// (as returned by `PieceTable::locate`).
#[derive(Debug, Clone, Copy)]
struct Span {
    first: usize,
    start_inner: usize,
    last: usize,
    end_inner: usize,
}

impl Span {
    /// Indexes of the pieces that hold text of the range.
    ///
    /// The piece at `last` counts only if the range ends inside it: with
    /// `end_inner == 0` the range ends exactly where that piece starts.
    /// An empty range touches nothing.
    fn touched(&self) -> Range<usize> {
        if self.first == self.last && self.start_inner == self.end_inner {
            return self.first..self.first; // empty range
        }
        let end = if self.end_inner > 0 { self.last + 1 } else { self.last };
        self.first..end
    }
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
    /// Add buffers, one per lane: lane k is the buffer for the k-th
    /// insert of a `Changes`. With N cursors typing, every keystroke
    /// has N inserts in the same order, so each cursor's text stays
    /// contiguous in its own buffer. Created on demand; a plain
    /// `insert` uses lane 0. Never empty.
    lanes: Vec<BufferId>,
}

impl PieceTable {
    /// An empty document.
    pub fn new() -> Self {
        Self::from_str("")
    }

    /// A document holding `text`, which becomes the original buffer.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        let original = Buffer::new(text);
        let pieces = if text.is_empty() {
            Vec::new() // no empty pieces
        } else {
            vec![Piece {
                buffer: BufferId(0),
                start: 0,
                len: text.len(),
            }]
        };
        let add = Buffer::new("");
        Self {
            buffers: vec![original, add],
            pieces,
            len: text.len(),
            lanes: vec![BufferId(1)],
        }
    }

    /// Length of the document in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of lines: line breaks + 1.
    ///
    /// Only `\n` counts as a line break (a `\r` before it is part of the
    /// line). An empty document has one empty line, and a trailing `\n`
    /// starts an empty last line: `"a\n"` has 2 lines.
    ///
    /// O(pieces · log n) for now; the tree will cache counts per node.
    pub fn line_count(&self) -> usize {
        let line_breaks: usize = self
            .pieces
            .iter()
            .map(|piece| self.piece_newlines(piece, piece.len).len())
            .sum();
        line_breaks + 1
    }

    /// The line and column of byte `offset`.
    ///
    /// ```text
    /// "ab\ncd":  offset 1 → (0, 1)   offset 2 → (0, 2)  (the \n itself)
    ///            offset 3 → (1, 0)   offset 5 → (1, 2)  (end of document)
    /// ```
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset.
    pub fn offset_to_point(&self, offset: usize) -> Result<Point, PositionError> {
        let (index, inner) = self.check_position(offset)?;

        let mut line = 0;
        let mut line_start = 0; // document offset where the current line starts
        let mut piece_start = 0; // document offset of the current piece

        // Pieces before `offset`, plus the part of the piece it is in.
        for (i, piece) in self.pieces.iter().enumerate().take(index + 1) {
            let upto = if i == index { inner } else { piece.len };
            let newlines = self.piece_newlines(piece, upto);
            if let Some(&last) = newlines.last() {
                line += newlines.len();
                // The line starts right after the last `\n` seen so far.
                line_start = piece_start + (last - piece.start) + 1;
            }
            piece_start += piece.len;
        }

        Ok(Point::new(line, offset - line_start))
    }

    /// The byte offset of `point`.
    ///
    /// Valid columns go from 0 up to the end of the line: the position of
    /// its `\n`, or the end of the document on the last line.
    ///
    /// # Errors
    ///
    /// - `LineOutOfBounds` if the line doesn't exist,
    /// - `ColumnOutOfBounds` if the column is past the end of the line,
    /// - `NotCharBoundary` if the column falls inside a character.
    pub fn point_to_offset(&self, point: Point) -> Result<usize, PositionError> {
        let line_start = self
            .line_start(point.line)
            .ok_or(PositionError::LineOutOfBounds {
                line: point.line,
                line_count: self.line_count(),
            })?;

        let column_error = PositionError::ColumnOutOfBounds {
            line: point.line,
            byte_col: point.byte_col,
        };
        let offset = line_start
            .checked_add(point.byte_col)
            .filter(|&offset| offset <= self.len)
            .ok_or(column_error.clone())?;

        // Past the end of the line, the offset lands on a later line.
        if self.offset_to_point(offset)?.line != point.line {
            return Err(column_error);
        }
        Ok(offset)
    }

    /// Document offset where `line` starts, or `None` if there is no
    /// such line. Line `k` starts right after the `k`-th `\n`.
    fn line_start(&self, line: usize) -> Option<usize> {
        if line == 0 {
            return Some(0);
        }
        let mut seen = 0; // newlines in the pieces before the current one
        let mut piece_start = 0;
        for piece in &self.pieces {
            let newlines = self.piece_newlines(piece, piece.len);
            if seen + newlines.len() >= line {
                let newline = newlines[line - seen - 1];
                return Some(piece_start + (newline - piece.start) + 1);
            }
            seen += newlines.len();
            piece_start += piece.len;
        }
        None
    }

    /// Is `offset` a valid position: inside the document and not inside
    /// a char? Like `str::is_char_boundary`.
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        if offset >= self.len {
            return offset == self.len;
        }
        let (index, inner) = self.locate(offset);
        // Piece starts are always boundaries (invariant).
        inner == 0 || self.piece_text(&self.pieces[index]).is_char_boundary(inner)
    }

    /// Snap `offset` to the nearest valid position instead of failing.
    ///
    /// - past the document end → the document end,
    /// - inside a char → its start (`Bias::Left`) or end (`Bias::Right`),
    /// - already valid → unchanged.
    ///
    /// For positions from outside that should be fixed rather than
    /// rejected, e.g. a mouse click mapped into the middle of a char.
    ///
    /// ```text
    /// "aé🦀":  clip(2, Left) = 1   clip(2, Right) = 3   clip(99, _) = 7
    /// ```
    pub fn clip(&self, offset: usize, bias: Bias) -> usize {
        if offset >= self.len {
            return self.len;
        }
        if self.is_char_boundary(offset) {
            return offset;
        }
        let snapped = match bias {
            Bias::Left => self.prev_char_boundary(offset),
            Bias::Right => self.next_char_boundary(offset),
        };
        snapped.expect("inside a char there is a boundary on both sides")
    }

    /// Snap `point` to the nearest valid position instead of failing.
    ///
    /// - below the last line → the document end,
    /// - past the end of its line → the line end (before its `\n`),
    /// - inside a char → its start (`Bias::Left`) or end (`Bias::Right`),
    /// - already valid → unchanged.
    ///
    /// For clicks past the end of a line or below the last line.
    ///
    /// ```text
    /// "ab\né":  (0, 9) → (0, 2)    (1, 1) Left → (1, 0)    (5, 0) → (1, 2)
    /// ```
    pub fn clip_point(&self, point: Point, bias: Bias) -> Point {
        let Some(line_start) = self.line_start(point.line) else {
            return self
                .offset_to_point(self.len)
                .expect("the document end is a valid position");
        };
        // The line ends at its `\n` (one before the next line's start),
        // or at the document end on the last line.
        let line_end = self
            .line_start(point.line + 1)
            .map_or(self.len, |next_start| next_start - 1);

        let offset = line_start.saturating_add(point.byte_col).min(line_end);
        // Line starts and ends are char boundaries, so snapping stays
        // on the same line.
        let offset = self.clip(offset, bias);
        Point::new(point.line, offset - line_start)
    }

    /// The smallest char boundary after `offset`: where the cursor goes
    /// when it moves one char right. `None` at or past the document end.
    ///
    /// Works for *any* offset, even one inside a char, so it never
    /// fails: its result is always a valid position.
    ///
    /// ```text
    /// "aé🦀":  boundaries 0, 1, 3, 7
    /// next(0) = 1   next(1) = 3   next(2) = 3 (inside é)   next(7) = None
    /// ```
    pub fn next_char_boundary(&self, offset: usize) -> Option<usize> {
        if offset >= self.len {
            return None;
        }
        let (index, inner) = self.locate(offset);
        let text = self.piece_text(&self.pieces[index]);
        // The piece ends on a boundary, so this always finds one.
        let next = (inner + 1..=text.len()).find(|&i| text.is_char_boundary(i))?;
        Some(offset - inner + next)
    }

    /// The largest char boundary before `offset`: where the cursor goes
    /// when it moves one char left. `None` at the document start.
    ///
    /// Like `next_char_boundary`, it works for any offset and never
    /// fails. (Past the document end that is the document end.)
    ///
    /// ```text
    /// "aé🦀":  boundaries 0, 1, 3, 7
    /// prev(7) = 3   prev(3) = 1   prev(2) = 1 (inside é)   prev(0) = None
    /// ```
    pub fn prev_char_boundary(&self, offset: usize) -> Option<usize> {
        if offset == 0 {
            return None;
        }
        if offset > self.len {
            return Some(self.len);
        }
        // Locate the byte just before `offset`: that char may start in the
        // previous piece when `offset` is on a piece boundary.
        let (index, inner) = self.locate(offset - 1);
        let text = self.piece_text(&self.pieces[index]);
        // Offset 0 of the piece is a boundary, so this always finds one.
        let prev = (0..=inner).rev().find(|&i| text.is_char_boundary(i))?;
        Some(offset - 1 - inner + prev)
    }

    /// Buffer offsets of the `\n`s in the first `upto` bytes of `piece`.
    fn piece_newlines(&self, piece: &Piece, upto: usize) -> &[usize] {
        let buffer = &self.buffers[piece.buffer.0 as usize];
        buffer.newlines_in(piece.start..piece.start + upto)
    }

    /// The document's text as `&str` chunks, one per piece, in order.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().map(|piece| self.piece_text(piece))
    }

    /// Insert `text` at byte `offset`.
    ///
    /// The text is appended to an add buffer and a piece pointing to it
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
        self.insert_in_lane(offset, text, 0)
    }

    /// `insert`, appending the text to the add buffer of `lane`.
    fn insert_in_lane(
        &mut self,
        offset: usize,
        text: &str,
        lane: usize,
    ) -> Result<(), PositionError> {
        let (index, inner) = self.check_position(offset)?;
        if text.is_empty() {
            return Ok(());
        }

        let buffer = self.lane_buffer(lane);
        let start = self.buffers[buffer.0 as usize].append(text);
        let new = Piece {
            buffer,
            start,
            len: text.len(),
        };
        self.len += text.len();

        if inner == 0 {
            // At a piece boundary. If the piece before ends exactly where
            // the new text landed in this lane's buffer (typical when
            // typing), just make it longer instead of adding a piece.
            if index > 0 {
                let prev = &mut self.pieces[index - 1];
                if prev.buffer == buffer && prev.start + prev.len == start {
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

    /// The add buffer of `lane`, creating lanes up to it if needed.
    fn lane_buffer(&mut self, lane: usize) -> BufferId {
        while self.lanes.len() <= lane {
            let id = BufferId(self.buffers.len() as u32);
            self.buffers.push(Buffer::new(""));
            self.lanes.push(id);
        }
        self.lanes[lane]
    }

    /// Delete the bytes in `range`.
    ///
    /// Every piece the range touches is replaced by what survives of it:
    /// at most a left part of the first piece and a right part of the
    /// last one. Pieces fully inside the range just disappear.
    ///
    /// ```text
    /// "> hello, world!", delete 3..10 ("ello, w"):
    /// before:  [> ] [h|ello] [,] [ w|orld] [!]
    ///                ^start          ^end
    /// after:   [> ] [h] [orld] [!]
    /// ```
    ///
    /// The deleted text stays in its buffer (buffers are append-only);
    /// only the pieces stop pointing at it.
    ///
    /// # Errors
    ///
    /// See [`PositionError`]. On error nothing changes.
    pub fn delete(&mut self, range: Range<usize>) -> Result<(), PositionError> {
        let span = self.check_range(range.clone())?;
        if range.is_empty() {
            return Ok(());
        }

        // What survives of the first and the last touched piece.
        let left = (span.start_inner > 0).then(|| Piece {
            len: span.start_inner,
            ..self.pieces[span.first]
        });
        let right = (span.end_inner > 0).then(|| {
            let piece = self.pieces[span.last];
            Piece {
                start: piece.start + span.end_inner,
                len: piece.len - span.end_inner,
                ..piece
            }
        });

        self.pieces.splice(span.touched(), left.into_iter().chain(right));
        self.len -= range.len();
        Ok(())
    }

    /// The text in `range` as `&str` chunks, in order, without copying.
    /// Each chunk is (part of) one piece; there are no empty chunks.
    ///
    /// ```text
    /// pieces:  [> ] [hello] [,] [ world] [!]
    /// 3..10:          ello   ,   w          → "ello", ",", " w"
    /// ```
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn chunks_in(
        &self,
        range: Range<usize>,
    ) -> Result<impl Iterator<Item = &str>, PositionError> {
        let span = self.check_range(range)?;
        let touched = span.touched();
        Ok(self.pieces[touched.clone()]
            .iter()
            .zip(touched)
            .map(move |(piece, index)| {
                // Cut the first piece at the start, the last one at the end.
                let from = if index == span.first { span.start_inner } else { 0 };
                let to = if index == span.last { span.end_inner } else { piece.len };
                &self.piece_text(piece)[from..to]
            }))
    }

    /// The text in `range`, copied into a `String`.
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn slice(&self, range: Range<usize>) -> Result<String, PositionError> {
        Ok(self.chunks_in(range)?.collect())
    }

    /// Validate `range` and locate both ends in the piece list.
    fn check_range(&self, range: Range<usize>) -> Result<Span, PositionError> {
        let Range { start, end } = range;
        if start > end {
            return Err(PositionError::ReversedRange { start, end });
        }
        let (first, start_inner) = self.check_position(start)?;
        let (last, end_inner) = self.check_position(end)?;
        Ok(Span {
            first,
            start_inner,
            last,
            end_inner,
        })
    }

    /// Apply `changes` to this document, in place.
    ///
    /// Walks the operations front to back with `pos`, a position in the
    /// document *as edited so far*: everything before `pos` already
    /// matches the new document, everything after it is still old.
    ///
    /// ```text
    /// "hello world", Retain(5) Insert("!") Retain(6) Insert("!"):
    ///   Retain(5)    pos 0 → 5
    ///   Insert("!")  insert at 5, pos → 6     "hello! world"
    ///   Retain(6)    pos → 12
    ///   Insert("!")  insert at 12, pos → 13   "hello! world!"
    /// ```
    ///
    /// # Errors
    ///
    /// The same as [`Changes::apply`]: the change must be made for this
    /// document. Everything is checked before anything is modified, so
    /// on error nothing changes.
    ///
    /// # Lanes
    ///
    /// The k-th insert goes to the add buffer of lane k. With N cursors
    /// typing, each cursor then appends to its own buffer and its piece
    /// keeps growing, instead of N new pieces per keystroke.
    pub fn apply(&mut self, changes: &Changes) -> Result<(), ApplyError> {
        self.check_changes(changes)?;

        let mut pos = 0;
        let mut lane = 0;
        for op in changes.ops() {
            match op {
                Operation::Retain(n) => pos += n,
                Operation::Delete(n) => {
                    self.delete(pos..pos + n).expect("checked by check_changes");
                }
                Operation::Insert(text) => {
                    self.insert_in_lane(pos, text, lane)
                        .expect("checked by check_changes");
                    pos += text.len();
                    lane += 1;
                }
            }
        }
        Ok(())
    }

    /// Check that `changes` fits this document: the right length, and
    /// every Retain/Delete ends on a char boundary (in the old document).
    fn check_changes(&self, changes: &Changes) -> Result<(), ApplyError> {
        if changes.len_before() != self.len {
            return Err(ApplyError::LengthMismatch {
                expected: changes.len_before(),
                actual: self.len,
            });
        }
        let mut old = 0; // position in the old document
        for op in changes.ops() {
            if let Operation::Retain(n) | Operation::Delete(n) = op {
                old += n;
                if !self.is_char_boundary(old) {
                    return Err(ApplyError::NotCharBoundary(old));
                }
            }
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
        for buffer in &self.buffers {
            let actual: Vec<usize> = buffer.text.match_indices('\n').map(|(i, _)| i).collect();
            assert_eq!(buffer.newlines, actual, "newlines out of sync with text");
        }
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

/// An invalid byte offset or range in a `PieceTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionError {
    /// The offset is past the end of the document.
    OutOfBounds { offset: usize, len: usize },
    /// The offset falls inside a UTF-8 character.
    NotCharBoundary(usize),
    /// The range ends before it starts, e.g. `5..3`.
    ReversedRange { start: usize, end: usize },
    /// The document has no such line.
    LineOutOfBounds { line: usize, line_count: usize },
    /// The column is past the end of its line.
    ColumnOutOfBounds { line: usize, byte_col: usize },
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
            Self::ReversedRange { start, end } => {
                write!(f, "range {start}..{end} ends before it starts")
            }
            Self::LineOutOfBounds { line, line_count } => {
                write!(f, "line {line} doesn't exist (document has {line_count})")
            }
            Self::ColumnOutOfBounds { line, byte_col } => {
                write!(f, "byte column {byte_col} is past the end of line {line}")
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

    // ---- delete ----

    #[test]
    fn delete_inside_one_piece() {
        let mut table = PieceTable::from_str("hello");
        table.delete(1..3).unwrap();
        assert_eq!(chunks(&table), ["h", "lo"]);
    }

    #[test]
    fn delete_a_whole_piece() {
        let mut table = PieceTable::from_str("hello world");
        table.insert(5, ",").unwrap(); // [hello][,][ world]
        table.delete(5..6).unwrap();
        assert_eq!(chunks(&table), ["hello", " world"]);
    }

    #[test]
    fn delete_across_pieces() {
        let mut table = PieceTable::from_str("hello world");
        table.insert(5, ",").unwrap();
        table.insert(0, "> ").unwrap();
        table.insert(table.len(), "!").unwrap();
        assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);

        table.delete(3..10).unwrap(); // "ello, w"
        assert_eq!(chunks(&table), ["> ", "h", "orld", "!"]);
        assert_eq!(table.len(), 8);
    }

    #[test]
    fn delete_prefix_and_suffix() {
        let mut table = PieceTable::from_str("abcdef");
        table.delete(0..2).unwrap();
        assert_eq!(chunks(&table), ["cdef"]);
        table.delete(2..4).unwrap();
        assert_eq!(chunks(&table), ["cd"]);
    }

    #[test]
    fn delete_everything() {
        let mut table = PieceTable::from_str("ab");
        table.insert(1, "x").unwrap();
        table.delete(0..3).unwrap();
        assert_eq!(chunks(&table), Vec::<&str>::new());
        assert!(table.is_empty());
    }

    #[test]
    fn deleting_an_empty_range_changes_nothing() {
        let mut table = PieceTable::from_str("abc");
        table.delete(1..1).unwrap();
        assert_eq!(chunks(&table), ["abc"]);
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn delete_errors() {
        let mut table = PieceTable::from_str("é!"); // é = 0..2, ! = 2..3
        assert_eq!(
            table.delete(2..1),
            Err(PositionError::ReversedRange { start: 2, end: 1 })
        );
        assert_eq!(
            table.delete(0..4),
            Err(PositionError::OutOfBounds { offset: 4, len: 3 })
        );
        assert_eq!(table.delete(1..3), Err(PositionError::NotCharBoundary(1)));
        assert_eq!(table.delete(0..1), Err(PositionError::NotCharBoundary(1)));
        assert_eq!(chunks(&table), ["é!"]);
    }

    // ---- slicing ----

    /// "> hello, world!" as [> ][hello][,][ world][!]
    fn five_pieces() -> PieceTable {
        let mut table = PieceTable::from_str("hello world");
        table.insert(5, ",").unwrap();
        table.insert(0, "> ").unwrap();
        table.insert(table.len(), "!").unwrap();
        assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);
        table
    }

    fn chunks_in(table: &PieceTable, range: Range<usize>) -> Vec<&str> {
        table.chunks_in(range).unwrap().collect()
    }

    #[test]
    fn chunks_in_cuts_first_and_last_piece() {
        let table = five_pieces();
        assert_eq!(chunks_in(&table, 3..10), ["ello", ",", " w"]);
        assert_eq!(table.slice(3..10), Ok("ello, w".to_string()));
    }

    #[test]
    fn chunks_in_inside_one_piece() {
        let table = five_pieces();
        assert_eq!(chunks_in(&table, 3..5), ["el"]);
    }

    #[test]
    fn chunks_in_on_piece_boundaries() {
        let table = five_pieces();
        // 2..8 is exactly [hello][,]: no cutting, [ world] not touched.
        assert_eq!(chunks_in(&table, 2..8), ["hello", ","]);
    }

    #[test]
    fn chunks_in_whole_document() {
        let table = five_pieces();
        assert_eq!(chunks_in(&table, 0..table.len()), chunks(&table));
    }

    #[test]
    fn empty_ranges_have_no_chunks() {
        let table = five_pieces();
        assert_eq!(chunks_in(&table, 2..2), Vec::<&str>::new()); // at a boundary
        assert_eq!(chunks_in(&table, 4..4), Vec::<&str>::new()); // inside a piece
        assert_eq!(table.slice(4..4), Ok(String::new()));
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn slice_errors() {
        let table = PieceTable::from_str("é!");
        assert_eq!(
            table.slice(2..1),
            Err(PositionError::ReversedRange { start: 2, end: 1 })
        );
        assert_eq!(
            table.slice(0..4),
            Err(PositionError::OutOfBounds { offset: 4, len: 3 })
        );
        assert_eq!(table.slice(1..3), Err(PositionError::NotCharBoundary(1)));
    }

    // ---- lines ----

    #[test]
    fn line_count_basics() {
        let count = |s: &str| PieceTable::from_str(s).line_count();
        assert_eq!(count(""), 1);
        assert_eq!(count("abc"), 1);
        assert_eq!(count("a\n"), 2); // trailing newline: empty last line
        assert_eq!(count("a\nb"), 2);
        assert_eq!(count("\n\n"), 3);
        assert_eq!(count("a\r\nb"), 2); // \r\n is one line break
    }

    #[test]
    fn line_count_follows_edits() {
        let mut table = PieceTable::from_str("one\ntwo");
        table.insert(3, "\nmiddle").unwrap(); // "one\nmiddle\ntwo"
        assert_eq!(table.line_count(), 3);
        table.delete(3..10).unwrap(); // removes "\nmiddle" again
        assert_eq!(table.to_string(), "one\ntwo");
        assert_eq!(table.line_count(), 2);
        table.delete(2..5).unwrap(); // removes "e\nt": joins the lines
        assert_eq!(table.to_string(), "onwo");
        assert_eq!(table.line_count(), 1);
    }

    #[test]
    fn newline_offsets_in_add_buffer() {
        let mut table = PieceTable::from_str("");
        table.insert(0, "a\nb").unwrap();
        table.insert(3, "\n").unwrap();
        // Offsets in the add buffer "a\nb\n", not in the document.
        assert_eq!(table.buffers[1].newlines, [1, 3]);
        assert_eq!(table.line_count(), 3);
    }

    // ---- offset ↔ point ----

    #[test]
    fn offset_to_point_in_one_piece() {
        let table = PieceTable::from_str("ab\ncd\n");
        let point = |offset| table.offset_to_point(offset).unwrap();
        assert_eq!(point(0), Point::new(0, 0));
        assert_eq!(point(2), Point::new(0, 2)); // the \n belongs to line 0
        assert_eq!(point(3), Point::new(1, 0));
        assert_eq!(point(5), Point::new(1, 2));
        assert_eq!(point(6), Point::new(2, 0)); // empty last line
    }

    #[test]
    fn offset_to_point_across_pieces() {
        let mut table = PieceTable::from_str("one\ntwo");
        table.insert(3, "\nmid").unwrap(); // [one][\nmid][\ntwo]
        assert_eq!(table.to_string(), "one\nmid\ntwo");
        let point = |offset| table.offset_to_point(offset).unwrap();
        assert_eq!(point(5), Point::new(1, 1)); // newline from the add buffer
        assert_eq!(point(9), Point::new(2, 1)); // newline from the original
        assert_eq!(point(11), Point::new(2, 3));
    }

    #[test]
    fn columns_are_bytes() {
        let table = PieceTable::from_str("é\r\nx");
        assert_eq!(table.offset_to_point(2), Ok(Point::new(0, 2))); // after é
        assert_eq!(table.offset_to_point(3), Ok(Point::new(0, 3))); // after \r
        assert_eq!(table.offset_to_point(4), Ok(Point::new(1, 0)));
        assert_eq!(table.point_to_offset(Point::new(0, 2)), Ok(2));
    }

    #[test]
    fn point_to_offset_valid_columns() {
        let table = PieceTable::from_str("ab\ncd");
        assert_eq!(table.point_to_offset(Point::new(0, 0)), Ok(0));
        assert_eq!(table.point_to_offset(Point::new(0, 2)), Ok(2)); // at the \n
        assert_eq!(table.point_to_offset(Point::new(1, 0)), Ok(3));
        assert_eq!(table.point_to_offset(Point::new(1, 2)), Ok(5)); // document end
    }

    #[test]
    fn point_to_offset_errors() {
        let table = PieceTable::from_str("ab\né");
        assert_eq!(
            table.point_to_offset(Point::new(2, 0)),
            Err(PositionError::LineOutOfBounds { line: 2, line_count: 2 })
        );
        // One past the \n would be on the next line.
        assert_eq!(
            table.point_to_offset(Point::new(0, 3)),
            Err(PositionError::ColumnOutOfBounds { line: 0, byte_col: 3 })
        );
        // Past the end of the document on the last line.
        assert_eq!(
            table.point_to_offset(Point::new(1, 3)),
            Err(PositionError::ColumnOutOfBounds { line: 1, byte_col: 3 })
        );
        // Inside é.
        assert_eq!(
            table.point_to_offset(Point::new(1, 1)),
            Err(PositionError::NotCharBoundary(4))
        );
        // No overflow panic for absurd columns.
        assert_eq!(
            table.point_to_offset(Point::new(1, usize::MAX)),
            Err(PositionError::ColumnOutOfBounds { line: 1, byte_col: usize::MAX })
        );
    }

    #[test]
    fn offset_to_point_errors() {
        let table = PieceTable::from_str("é");
        assert_eq!(
            table.offset_to_point(3),
            Err(PositionError::OutOfBounds { offset: 3, len: 2 })
        );
        assert_eq!(table.offset_to_point(1), Err(PositionError::NotCharBoundary(1)));
    }

    // ---- char boundaries ----

    #[test]
    fn next_char_boundary_steps_over_whole_chars() {
        let table = PieceTable::from_str("aé🦀"); // boundaries 0, 1, 3, 7
        let next = |offset| table.next_char_boundary(offset);
        assert_eq!(next(0), Some(1));
        assert_eq!(next(1), Some(3));
        assert_eq!(next(3), Some(7));
        assert_eq!(next(7), None); // document end
        assert_eq!(next(2), Some(3)); // from inside é
        assert_eq!(next(5), Some(7)); // from inside 🦀
        assert_eq!(next(100), None);
    }

    #[test]
    fn prev_char_boundary_steps_over_whole_chars() {
        let table = PieceTable::from_str("aé🦀");
        let prev = |offset| table.prev_char_boundary(offset);
        assert_eq!(prev(7), Some(3));
        assert_eq!(prev(3), Some(1));
        assert_eq!(prev(1), Some(0));
        assert_eq!(prev(0), None); // document start
        assert_eq!(prev(2), Some(1)); // from inside é
        assert_eq!(prev(5), Some(3)); // from inside 🦀
        assert_eq!(prev(100), Some(7));
    }

    #[test]
    fn char_boundaries_across_pieces() {
        let mut table = PieceTable::from_str("é🦀");
        table.insert(2, "x").unwrap(); // [é][x][🦀]
        assert_eq!(table.next_char_boundary(2), Some(3)); // over x
        assert_eq!(table.next_char_boundary(3), Some(7)); // over 🦀
        assert_eq!(table.prev_char_boundary(3), Some(2)); // back over x
        assert_eq!(table.prev_char_boundary(2), Some(0)); // back into the previous piece
    }

    // ---- clip ----

    #[test]
    fn is_char_boundary_checks_any_offset() {
        let mut table = PieceTable::from_str("é🦀"); // é 0..2, 🦀 2..6
        table.insert(2, "x").unwrap(); // [é][x][🦀]: é 0..2, x 2..3, 🦀 3..7
        let valid: Vec<usize> = (0..=9).filter(|&o| table.is_char_boundary(o)).collect();
        assert_eq!(valid, [0, 2, 3, 7]);
    }

    #[test]
    fn clip_snaps_inside_a_char() {
        let table = PieceTable::from_str("aé🦀"); // boundaries 0, 1, 3, 7
        assert_eq!(table.clip(2, Bias::Left), 1);
        assert_eq!(table.clip(2, Bias::Right), 3);
        assert_eq!(table.clip(5, Bias::Left), 3);
        assert_eq!(table.clip(5, Bias::Right), 7);
    }

    #[test]
    fn clip_keeps_valid_offsets() {
        let table = PieceTable::from_str("aé🦀");
        for offset in [0, 1, 3, 7] {
            assert_eq!(table.clip(offset, Bias::Left), offset);
            assert_eq!(table.clip(offset, Bias::Right), offset);
        }
    }

    #[test]
    fn clip_past_the_end() {
        let table = PieceTable::from_str("ab");
        assert_eq!(table.clip(99, Bias::Left), 2);
        assert_eq!(PieceTable::new().clip(5, Bias::Right), 0);
    }

    #[test]
    fn clip_point_past_line_end() {
        let table = PieceTable::from_str("ab\ncd\né"); // é is line 2, bytes 6..8
        let clip = |line, col| table.clip_point(Point::new(line, col), Bias::Left);
        assert_eq!(clip(0, 1), Point::new(0, 1)); // valid: unchanged
        assert_eq!(clip(0, 9), Point::new(0, 2)); // before the \n
        assert_eq!(clip(1, 99), Point::new(1, 2));
        assert_eq!(clip(2, 5), Point::new(2, 2)); // last line: document end
        assert_eq!(clip(2, usize::MAX), Point::new(2, 2)); // no overflow
    }

    #[test]
    fn clip_point_inside_a_char() {
        let table = PieceTable::from_str("ab\né");
        assert_eq!(table.clip_point(Point::new(1, 1), Bias::Left), Point::new(1, 0));
        assert_eq!(table.clip_point(Point::new(1, 1), Bias::Right), Point::new(1, 2));
    }

    #[test]
    fn clip_point_below_last_line() {
        let table = PieceTable::from_str("ab\ncd");
        assert_eq!(table.clip_point(Point::new(7, 0), Bias::Left), Point::new(1, 2));

        let table = PieceTable::from_str("a\n"); // line 1 exists, empty
        assert_eq!(table.clip_point(Point::new(1, 5), Bias::Left), Point::new(1, 0));
        assert_eq!(table.clip_point(Point::new(2, 0), Bias::Left), Point::new(1, 0));

        let empty = PieceTable::new();
        assert_eq!(empty.clip_point(Point::new(3, 3), Bias::Right), Point::new(0, 0));
    }

    // ---- apply ----

    use crate::change::Edit;

    #[test]
    fn apply_multi_cursor_insert() {
        let mut table = PieceTable::from_str("hello world");
        let changes = Changes::from_edits("hello world", [Edit::new(5..5, "!"), Edit::new(11..11, "!")])
            .unwrap();
        table.apply(&changes).unwrap();
        assert_eq!(chunks(&table), ["hello", "!", " world", "!"]);
    }

    #[test]
    fn apply_replace_and_delete() {
        let doc = "foo bar baz";
        let mut table = PieceTable::from_str(doc);
        let changes = Changes::from_edits(doc, [Edit::new(4..7, "qux"), Edit::new(8..11, "")]).unwrap();
        table.apply(&changes).unwrap();
        assert_eq!(table.to_string(), "foo qux ");
    }

    #[test]
    fn apply_length_mismatch_changes_nothing() {
        let mut table = PieceTable::from_str("abc");
        let changes = Changes::from_edits("ab", [Edit::new(0..0, "x")]).unwrap();
        assert_eq!(
            table.apply(&changes),
            Err(ApplyError::LengthMismatch { expected: 2, actual: 3 })
        );
        assert_eq!(chunks(&table), ["abc"]);
    }

    #[test]
    fn apply_bad_boundary_changes_nothing() {
        // Made for "ab!" (3 bytes), applied to "é!" (also 3 bytes): the
        // insert at 0 would be fine, but the delete ends inside é.
        let mut table = PieceTable::from_str("é!");
        let changes = Changes::from_edits("ab!", [Edit::new(0..0, "x"), Edit::new(0..1, "")]).unwrap();
        assert_eq!(table.apply(&changes), Err(ApplyError::NotCharBoundary(1)));
        assert_eq!(chunks(&table), ["é!"]);
    }

    // ---- multi-cursor fragmentation ----

    use crate::change::Assoc;

    /// Simulate `cursors` cursors typing "a" `keystrokes` times, the way
    /// an editor would: one `Changes` per keystroke, then move every
    /// cursor past its own "a" with `map_pos`.
    ///
    /// The document is "line\n" per cursor, each cursor before a `\n`.
    fn type_with_cursors(cursors: usize, keystrokes: usize) -> PieceTable {
        let mut table = PieceTable::from_str(&"line\n".repeat(cursors));
        let mut positions: Vec<usize> = (0..cursors).map(|i| i * 5 + 4).collect();

        for _ in 0..keystrokes {
            keystroke(&mut table, &mut positions);
        }

        let typed = "a".repeat(keystrokes);
        assert_eq!(table.to_string(), format!("line{typed}\n").repeat(cursors));
        table.check_invariants();
        table
    }

    /// One keystroke: type "a" at every cursor, then move the cursors.
    fn keystroke(table: &mut PieceTable, positions: &mut [usize]) {
        let doc = table.to_string();
        let edits = positions.iter().map(|&p| Edit::new(p..p, "a"));
        let changes = Changes::from_edits(&doc, edits).unwrap();
        table.apply(&changes).unwrap();
        for p in positions.iter_mut() {
            *p = changes.map_pos(*p, Assoc::After).unwrap();
        }
    }

    #[test]
    fn one_cursor_typing_stays_compact() {
        // [line] [aaaa…] [\n]: the typing optimization extends one piece.
        for keystrokes in [1, 10, 100] {
            assert_eq!(type_with_cursors(1, keystrokes).pieces.len(), 3);
        }
    }

    #[test]
    fn multi_cursor_typing_stays_compact() {
        // The first keystroke splits the original piece around every
        // cursor: 2N + 1 pieces. With lanes, every later keystroke
        // extends each cursor's piece in its own buffer:
        //
        //   lane 0: a₁ b₁ c₁ …    lane 1: a₂ b₂ c₂ …    lane 2: a₃ b₃ c₃ …
        //
        // (With one shared add buffer it was N·(K + 1) + 1.)
        let n = 3;
        for k in [1, 4, 50] {
            let table = type_with_cursors(n, k);
            assert_eq!(table.pieces.len(), 2 * n + 1, "{k} keystrokes");
            assert_eq!(table.buffers.len(), 1 + n); // original + one per lane
        }
    }

    #[test]
    fn removing_a_cursor_costs_one_keystroke_of_pieces() {
        let mut table = PieceTable::from_str(&"line\n".repeat(3));
        let mut positions = vec![4, 9, 14];
        keystroke(&mut table, &mut positions);
        keystroke(&mut table, &mut positions);
        assert_eq!(table.pieces.len(), 7);

        // Drop the first cursor: the others shift down one lane, into
        // buffers whose tails belong to someone else, so each of them
        // gets a new piece once...
        positions.remove(0);
        keystroke(&mut table, &mut positions);
        assert_eq!(table.pieces.len(), 9);

        // ...and from then on they extend those new pieces again.
        keystroke(&mut table, &mut positions);
        keystroke(&mut table, &mut positions);
        assert_eq!(table.pieces.len(), 9);
        assert_eq!(table.to_string(), "lineaa\nlineaaaaa\nlineaaaaa\n");
    }

    /// Prints piece counts for bigger numbers. Not a check, a measurement:
    /// `cargo test fragmentation_table -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn fragmentation_table() {
        println!("{:>8} {:>11} {:>8}", "cursors", "keystrokes", "pieces");
        for cursors in [1, 10, 100] {
            for keystrokes in [10, 100] {
                let pieces = type_with_cursors(cursors, keystrokes).pieces.len();
                println!("{cursors:>8} {keystrokes:>11} {pieces:>8}");
            }
        }
    }

    mod props {
        use super::*;
        use proptest::prelude::*;
        use proptest::sample::Index;

        fn char_boundaries(s: &str) -> Vec<usize> {
            s.char_indices().map(|(i, _)| i).chain([s.len()]).collect()
        }

        /// Valid sorted edits for `doc` from random seeds: sorted pairs of
        /// random char boundaries are non-overlapping ranges. (Same idea
        /// as `make_edits` in the `change` tests.)
        fn make_edits(doc: &str, raw: Vec<(Index, Index, String)>) -> Vec<Edit> {
            let boundaries = char_boundaries(doc);
            let mut points: Vec<usize> = raw
                .iter()
                .flat_map(|(a, b, _)| [*a.get(&boundaries), *b.get(&boundaries)])
                .collect();
            points.sort();
            points
                .chunks(2)
                .zip(raw)
                .map(|(p, (_, _, text))| Edit::new(p[0]..p[1], text))
                .collect()
        }

        fn text(max: usize) -> impl Strategy<Value = String> {
            prop::collection::vec(any::<char>(), 0..=max).prop_map(String::from_iter)
        }

        proptest! {
            #[test]
            fn apply_matches_changes_apply(
                initial in text(20),
                // Inserts first, so the table is cut into many pieces.
                pre_inserts in prop::collection::vec((any::<Index>(), text(3)), 0..8),
                raw_changes in prop::collection::vec(
                    prop::collection::vec((any::<Index>(), any::<Index>(), text(5)), 0..6),
                    1..4,
                ),
            ) {
                let mut table = PieceTable::from_str(&initial);
                for (index, text) in pre_inserts {
                    let offset = *index.get(&char_boundaries(&table.to_string()));
                    table.insert(offset, &text).unwrap();
                }

                // Several changes in a row, each made for the current text.
                for raw in raw_changes {
                    let doc = table.to_string();
                    let changes = Changes::from_edits(&doc, make_edits(&doc, raw)).unwrap();
                    let expected = changes.apply(&doc).unwrap();

                    table.apply(&changes).unwrap();
                    table.check_invariants();
                    prop_assert_eq!(table.to_string(), expected);
                }
            }

            #[test]
            fn from_str_round_trips(text in any::<String>()) {
                let table = PieceTable::from_str(&text);
                table.check_invariants();
                prop_assert_eq!(table.len(), text.len());
                prop_assert_eq!(table.to_string(), text);
            }

            #[test]
            fn edits_match_string(
                initial in text(20),
                ops in prop::collection::vec(
                    (
                        any::<bool>(),
                        any::<Index>(),
                        any::<Index>(),
                        text(5),
                        any::<(Index, Index)>(),
                        any::<Index>(),
                        any::<(Index, Index)>(),
                    ),
                    0..30,
                ),
            ) {
                let mut model = initial.clone();
                let mut table = PieceTable::from_str(&initial);

                for (is_insert, a, b, text, slice_ends, raw_offset, raw_point) in ops {
                    // Pick valid char boundaries in the current document.
                    let boundaries = char_boundaries(&model);
                    let a = *a.get(&boundaries);
                    let b = *b.get(&boundaries);

                    if is_insert {
                        model.insert_str(a, &text);
                        table.insert(a, &text).unwrap();
                    } else {
                        let range = a.min(b)..a.max(b);
                        model.replace_range(range.clone(), "");
                        table.delete(range).unwrap();
                    }

                    table.check_invariants();
                    prop_assert_eq!(table.len(), model.len());
                    prop_assert_eq!(table.to_string(), model.clone());
                    prop_assert_eq!(table.line_count(), model.matches('\n').count() + 1);

                    // A random slice of the new document.
                    let boundaries = char_boundaries(&model);
                    let (c, d) = (*slice_ends.0.get(&boundaries), *slice_ends.1.get(&boundaries));
                    let range = c.min(d)..c.max(d);
                    let chunks: Vec<&str> = table.chunks_in(range.clone()).unwrap().collect();
                    prop_assert!(chunks.iter().all(|c| !c.is_empty()), "empty chunk: {chunks:?}");
                    prop_assert_eq!(chunks.concat(), &model[range]);

                    // offset → point → offset, with the model computed
                    // straight from the String.
                    let before = &model[..c];
                    let expected = Point::new(
                        before.matches('\n').count(),
                        c - before.rfind('\n').map_or(0, |i| i + 1),
                    );
                    prop_assert_eq!(table.offset_to_point(c), Ok(expected));
                    prop_assert_eq!(table.point_to_offset(expected), Ok(c));

                    // Walking char by char visits exactly the char
                    // boundaries, forwards and backwards.
                    let forward: Vec<usize> =
                        std::iter::successors(Some(0), |&o| table.next_char_boundary(o)).collect();
                    prop_assert_eq!(&forward, &boundaries);
                    let mut backward: Vec<usize> =
                        std::iter::successors(Some(table.len()), |&o| table.prev_char_boundary(o))
                            .collect();
                    backward.reverse();
                    prop_assert_eq!(&backward, &boundaries);

                    // Any byte offset, valid or not, up to 2 past the end.
                    let o = raw_offset.index(model.len() + 3);
                    prop_assert_eq!(table.is_char_boundary(o), model.is_char_boundary(o));
                    let left = table.clip(o, Bias::Left);
                    let right = table.clip(o, Bias::Right);
                    let clamped = o.min(model.len());
                    // Valid, and the closest boundary on its side.
                    prop_assert!(model.is_char_boundary(left) && model.is_char_boundary(right));
                    prop_assert!(left <= clamped && clamped <= right);
                    prop_assert!((left + 1..clamped).all(|i| !model.is_char_boundary(i)));
                    prop_assert!((clamped + 1..right).all(|i| !model.is_char_boundary(i)));

                    // Any point, valid or not: up to 2 lines below the
                    // last one, columns up to 40 bytes.
                    let line_count = table.line_count();
                    let point = Point::new(raw_point.0.index(line_count + 2), raw_point.1.index(41));
                    for bias in [Bias::Left, Bias::Right] {
                        let clipped = table.clip_point(point, bias);
                        prop_assert!(table.point_to_offset(clipped).is_ok(), "{clipped:?} invalid");
                        if point.line < line_count {
                            prop_assert_eq!(clipped.line, point.line);
                        }
                        if table.point_to_offset(point).is_ok() {
                            prop_assert_eq!(clipped, point);
                        }
                    }
                }
            }
        }
    }
}
