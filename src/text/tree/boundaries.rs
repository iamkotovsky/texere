//! Char boundaries and valid positions: checking, stepping to the
//! next or previous boundary, and snapping a position onto one.

use std::ops::Range;


use super::node::{find_entry, Node};
use super::PieceTree;
use crate::change::TextSource;
use crate::text::piece::Piece;
use crate::text::position::{Bias, Point, PositionError};

impl PieceTree {
    /// Is `offset` a valid position: inside the document and not inside
    /// a char? Like `str::is_char_boundary`.
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        match self.locate(offset) {
            // Piece starts are always boundaries (invariant).
            Some((piece, inner)) => inner == 0 || self.piece_text(&piece).is_char_boundary(inner),
            None => offset == self.len(),
        }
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
        let (piece, inner) = self.locate(offset)?;
        let text = self.piece_text(&piece);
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
        if offset > self.len() {
            return Some(self.len());
        }
        // Locate the byte just before `offset`: that char may start in the
        // previous piece (even the previous leaf) when `offset` is on a
        // piece boundary.
        let (piece, inner) = self.locate(offset - 1)?;
        let text = self.piece_text(&piece);
        // Offset 0 of the piece is a boundary, so this always finds one.
        let prev = (0..=inner).rev().find(|&i| text.is_char_boundary(i))?;
        Some(offset - 1 - inner + prev)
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
        if offset >= self.len() {
            return self.len();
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
        let Some(line) = self.line_range(point.line) else {
            return self
                .offset_to_point(self.len())
                .expect("the document end is a valid position");
        };
        let offset = line.start.saturating_add(point.byte_col).min(line.end);
        // Line starts and ends are char boundaries, so snapping stays
        // on the same line.
        let offset = self.clip(offset, bias);
        Point::new(point.line, offset - line.start)
    }

    /// The first of `offsets` (ascending, at most the length) that is not
    /// a char boundary, or `None` if all are.
    ///
    /// Like `is_char_boundary` for each offset, but it remembers the leaf
    /// of the last one: the next offset, if it is in the same leaf, is
    /// found by scanning that leaf's pieces instead of walking down from
    /// the root again. (A backspace patch checks the end of a Retain and
    /// of a Delete one byte apart: one walk for both.)
    pub(super) fn first_non_boundary(&self, offsets: impl IntoIterator<Item = usize>) -> Option<usize> {
        let mut leaf: &[Piece] = &[];
        let mut leaf_start = 0; // document offset of the leaf's first byte
        let mut leaf_end = 0; // and just past its last
        for offset in offsets {
            debug_assert!(offset >= leaf_start && offset <= self.len());
            if offset >= self.len() {
                continue; // the end is always a boundary
            }
            if offset >= leaf_end {
                (leaf, leaf_start, leaf_end) = self.leaf_at(offset);
            }
            let (index, inner) = find_entry(leaf, offset - leaf_start, |p| p.len, Bias::Right);
            // Piece starts are always boundaries (invariant).
            if inner != 0 && !self.piece_text(&leaf[index]).is_char_boundary(inner) {
                return Some(offset);
            }
        }
        None
    }

    /// The pieces of the leaf holding byte `offset` (< the length), and
    /// the document offsets where the leaf starts and ends.
    pub(super) fn leaf_at(&self, offset: usize) -> (&[Piece], usize, usize) {
        let mut node = &*self.root;
        let mut inner = offset;
        let mut bytes = self.len(); // of `node`
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, rest) =
                        find_entry(children, inner, |c| c.metrics.bytes, Bias::Right);
                    node = &children[index].node;
                    bytes = children[index].metrics.bytes;
                    inner = rest;
                }
                Node::Leaf(pieces) => {
                    let start = offset - inner;
                    return (pieces, start, start + bytes);
                }
            }
        }
    }

    /// Check that `range` is ordered and both ends are valid positions.
    pub(super) fn check_range(&self, range: &Range<usize>) -> Result<(), PositionError> {
        let &Range { start, end } = range;
        if start > end {
            return Err(PositionError::ReversedRange { start, end });
        }
        self.check_position(start)?;
        self.check_position(end)
    }

    /// Check that `offset` is in bounds and on a char boundary.
    ///
    /// Piece boundaries are always char boundaries (invariant), so only
    /// an offset inside a piece needs looking at its text.
    pub(super) fn check_position(&self, offset: usize) -> Result<(), PositionError> {
        if offset > self.len() {
            return Err(PositionError::OutOfBounds {
                offset,
                len: self.len(),
            });
        }
        if let Some((piece, inner)) = self.locate(offset)
            && inner != 0
            && !self.buffers[piece.buffer.index()]
                .text
                .is_char_boundary(piece.start + inner)
        {
            return Err(PositionError::NotCharBoundary(offset));
        }
        Ok(())
    }
}
