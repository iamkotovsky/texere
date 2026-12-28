//! Lines and points: line breaks counted in the metrics, so a line or
//! the line of an offset is one walk down the tree.

use std::ops::Range;


use super::node::{find_entry, Node};
use super::PieceTree;
use crate::text::position::{Bias, Point, PositionError};

impl PieceTree {
    /// Number of lines: line breaks + 1. O(1).
    ///
    /// Only `\n` counts as a line break. An empty document has one empty
    /// line, and a trailing `\n` starts an empty last line: `"a\n"` has
    /// 2 lines.
    pub fn line_count(&self) -> usize {
        self.metrics.line_breaks + 1
    }

    /// The line and column of byte `offset`.
    ///
    /// ```text
    /// "ab\ncd":  offset 1 → (0, 1)   offset 2 → (0, 2)  (the \n itself)
    ///            offset 3 → (1, 0)   offset 5 → (1, 2)  (end of document)
    /// ```
    ///
    /// Two walks down the tree, O(log n): `line_of_unchecked` for the line, then
    /// `line_start` for where it starts.
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset.
    pub fn offset_to_point(&self, offset: usize) -> Result<Point, PositionError> {
        self.check_position(offset)?;
        let line = self.line_of_unchecked(offset);
        let line_start = self.line_start(line).expect("the line of an offset exists");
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
            .filter(|&offset| offset <= self.len())
            .ok_or(column_error.clone())?;
        self.check_position(offset)?;
        // Past the end of the line, the offset lands on a later line.
        if self.line_of_unchecked(offset) != point.line {
            return Err(column_error);
        }
        Ok(offset)
    }

    /// The line `offset` is on: the number of `\n`s before it. `None` past
    /// the end of the document.
    ///
    /// An offset inside a char is fine: its line doesn't depend on char
    /// boundaries. One walk down the tree, O(log n), without the checks
    /// `offset_to_point` makes.
    ///
    /// ```text
    /// "ab\ncd":  line_of(2) = 0 (the \n ends line 0)   line_of(3) = 1   line_of(9) = None
    /// ```
    pub fn line_of(&self, offset: usize) -> Option<usize> {
        (offset <= self.len()).then(|| self.line_of_unchecked(offset))
    }

    /// Where `line` starts and ends, without its `\n` (the last line ends
    /// at the document end). `None` if there is no such line.
    ///
    /// ```text
    /// "ab\ncd\n":  line 0 → 0..2   line 1 → 3..5   line 2 → 6..6 (empty)   line 3 → None
    /// ```
    ///
    /// Two walks down the tree, O(log n). Both ends are char boundaries.
    pub fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let start = self.line_start(line)?;
        let end = self.line_start(line + 1).map_or(self.len(), |next| next - 1);
        Some(start..end)
    }

    /// The line `offset` is on: the number of `\n` before it.
    ///
    /// Seeks by bytes and adds up line breaks: at each internal node, the
    /// line breaks of the children it skips; in the leaf, the `\n`s in
    /// the pieces (and the part of a piece) before the offset.
    ///
    /// Requires `offset <= len`. Boundaries go left, so that `len` itself
    /// (the end of the last child) can be sought; at a boundary both
    /// sides give the same count anyway.
    pub(super) fn line_of_unchecked(&self, offset: usize) -> usize {
        let mut node = &*self.root;
        let mut offset = offset;
        let mut line = 0;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Left);
                    line += children[..index]
                        .iter()
                        .map(|c| c.metrics.line_breaks)
                        .sum::<usize>();
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(pieces) => {
                    // Whole pieces before `offset` add their stored count;
                    // only the piece holding it is searched.
                    for piece in pieces {
                        if offset == 0 {
                            break;
                        }
                        if offset >= piece.len {
                            line += piece.line_breaks();
                            offset -= piece.len;
                        } else {
                            let buffer = &self.buffers[piece.buffer.index()];
                            line += buffer.newlines_in(piece.start..piece.start + offset).len();
                            break;
                        }
                    }
                    return line;
                }
            }
        }
    }

    /// The offset where `line` starts, or `None` if there is no such
    /// line. Line `k` starts right after the `k`-th `\n` (counting from
    /// 1), so this looks for `\n` number `k - 1` counting from 0.
    ///
    /// ```text
    /// "ab\ncd":  line 0 → 0   line 1 → 3   line 2 → None
    /// ```
    ///
    /// One walk down the tree, O(log n): seeks by line breaks and adds up
    /// bytes, the mirror of `line_of`. `Bias::Right` because the wanted
    /// `\n` is *in* the entry, so entries without line breaks are skipped.
    /// In the piece holding it, one binary search in its buffer.
    pub fn line_start(&self, line: usize) -> Option<usize> {
        if line == 0 {
            return Some(0);
        }
        if line > self.metrics.line_breaks {
            return None;
        }
        let mut node = &*self.root;
        let mut newline = line - 1; // which `\n`, counting from 0
        let mut offset = 0;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, newline, |c| c.metrics.line_breaks, Bias::Right);
                    offset += children[..index].iter().map(|c| c.metrics.bytes).sum::<usize>();
                    node = &children[index].node;
                    newline = inner;
                }
                Node::Leaf(pieces) => {
                    for piece in pieces {
                        // Skip pieces by their stored count; search only
                        // the piece that holds the wanted `\n`.
                        if newline < piece.line_breaks() {
                            let at = self.buffers[piece.buffer.index()]
                                .nth_newline_from(piece.start, newline)
                                .expect("the piece holds this newline");
                            return Some(offset + (at - piece.start) + 1);
                        }
                        newline -= piece.line_breaks();
                        offset += piece.len;
                    }
                    unreachable!("the metrics promised this newline");
                }
            }
        }
    }
}
