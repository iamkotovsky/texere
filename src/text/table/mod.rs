//! The piece table: a document as a `Vec` of pieces.

use std::fmt;
use std::ops::Range;

use super::buffer::{Buffer, BufferId};
use super::piece::Piece;
use super::position::{Bias, Point, PositionError};
use crate::change::{ApplyError, Changes, Operation, TextSource};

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
                buffer: BufferId::new(0),
                start: 0,
                len: text.len(),
            }]
        };
        let add = Buffer::new("");
        Self {
            buffers: vec![original, add],
            pieces,
            len: text.len(),
            lanes: vec![BufferId::new(1)],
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
        self.buffer(piece.buffer)
            .newlines_in(piece.start..piece.start + upto)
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
        let start = self.buffers[buffer.index()].append(text);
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
                if prev.buffer == buffer && prev.end() == start {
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
            let id = BufferId::new(self.buffers.len());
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
            let text = &self.buffer(piece.buffer).text;
            if !text.is_char_boundary(piece.start + inner) {
                return Err(PositionError::NotCharBoundary(offset));
            }
        }
        Ok((index, inner))
    }

    fn buffer(&self, id: BufferId) -> &Buffer {
        &self.buffers[id.index()]
    }

    fn piece_text(&self, piece: &Piece) -> &str {
        &self.buffer(piece.buffer).text[piece.start..piece.end()]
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
            let text = &self.buffer(piece.buffer).text;
            assert!(piece.end() <= text.len(), "piece {piece:?} past buffer end");
            assert!(text.is_char_boundary(piece.start), "{piece:?} start");
            assert!(text.is_char_boundary(piece.end()), "{piece:?} end");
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
/// Lets `Changes::from_edits` and `Changes::invert` read the document
/// directly, in O(log n) per lookup, instead of from a rendered `String`.
impl TextSource for PieceTable {
    fn len(&self) -> usize {
        PieceTable::len(self) // the inherent method, not this one
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        PieceTable::is_char_boundary(self, offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        let chunks = self.chunks_in(range).expect("callers pass checked ranges");
        out.extend(chunks);
    }
}

impl fmt::Display for PieceTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
