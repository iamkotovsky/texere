//! Reading the text: chunks (a piece's text at a time), slices, and
//! the walk over the pieces in order.

use std::borrow::Cow;
use std::ops::Range;
use std::slice;

use super::node::{find_entry, Child, Node};
use super::PieceTree;
use crate::text::piece::Piece;
use crate::text::position::{Bias, PositionError};

impl PieceTree {
    /// The document's text as `&str` chunks, one per piece, in order.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.pieces().map(|piece| self.piece_text(piece))
    }

    /// The text in `range` as `&str` chunks, in order, without copying.
    /// Each chunk is (part of) one piece; there are no empty chunks.
    ///
    /// ```text
    /// pieces:  [> ] [hello] [,] [ world] [!]
    /// 3..10:          ello   ,   w          → "ello", ",", " w"
    /// ```
    ///
    /// O(log n) to find the start, then O(1) per chunk (amortized: the
    /// walk climbs the tree only between leaves).
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn chunks_in(
        &self,
        range: Range<usize>,
    ) -> Result<impl Iterator<Item = &str>, PositionError> {
        self.check_range(&range)?;
        let Range { start, end } = range;
        // An empty range may sit at the document end, where there is no
        // piece to start from.
        let (pieces, mut skip) = if start < end {
            Pieces::from_offset(&self.root, start)
        } else {
            (Pieces::empty(), 0)
        };
        let mut remaining = end - start;
        Ok(pieces.map_while(move |piece| {
            if remaining == 0 {
                return None; // past the end of the range: stop the walk
            }
            // Cut the first piece at the start (`skip`), the last one at
            // the end (`remaining`).
            let text = self.piece_text(piece);
            let to = (skip + remaining).min(text.len());
            let chunk = &text[skip..to];
            remaining -= chunk.len();
            skip = 0;
            Some(chunk)
        }))
    }

    /// The text in `range`, borrowed when it lies in one piece and
    /// joined into a `String` only when it spans several.
    ///
    /// ```text
    /// pieces:  [> ] [hello] [,] [ world] [!]
    /// 3..5 → Borrowed("el")     3..10 → Owned("ello, w")
    /// ```
    ///
    /// For reading a short range often, as a renderer reads lines
    /// ([`line`](Self::line) is this with the line break taken off):
    /// most lines and selections lie in one piece, and cost no copy.
    /// O(log n) to find the start, then O(its length) only if joined.
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn text_in(&self, range: Range<usize>) -> Result<Cow<'_, str>, PositionError> {
        let len = range.len();
        let mut chunks = self.chunks_in(range)?;
        Ok(match (chunks.next(), chunks.next()) {
            (None, _) => Cow::Borrowed(""),
            (Some(one), None) => Cow::Borrowed(one),
            (Some(first), Some(second)) => {
                let mut joined = String::with_capacity(len);
                joined.push_str(first);
                joined.push_str(second);
                joined.extend(chunks);
                Cow::Owned(joined)
            }
        })
    }

    /// The text in `range`, copied into a `String`.
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn slice(&self, range: Range<usize>) -> Result<String, PositionError> {
        Ok(self.chunks_in(range)?.collect())
    }

    /// All pieces in document order.
    pub(super) fn pieces(&self) -> Pieces<'_> {
        Pieces::new(&self.root)
    }

    /// Find the piece containing `offset`, and the offset inside it.
    /// `None` for `offset >= len` (there is no piece at the end).
    ///
    /// Walks from the root down to a leaf. At each internal node it
    /// subtracts the bytes of the children it skips, so the offset
    /// becomes relative to the child it enters. O(depth · `MAX_ENTRIES`).
    ///
    /// An offset on a boundary belongs to the piece that starts there,
    /// so `inner == 0` means "at a boundary".
    pub(super) fn locate(&self, offset: usize) -> Option<(Piece, usize)> {
        if offset >= self.len() {
            return None;
        }
        let mut node = &*self.root;
        let mut offset = offset;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Right);
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(pieces) => {
                    let (index, inner) = find_entry(pieces, offset, |p| p.len, Bias::Right);
                    return Some((pieces[index], inner));
                }
            }
        }
    }

    /// The text a piece points to.
    pub(super) fn piece_text(&self, piece: &Piece) -> &str {
        &self.buffers[piece.buffer.index()].text[piece.start..piece.end()]
    }
}

/// Iterator over a tree's pieces in document order: a depth-first walk
/// that keeps its position in an explicit stack instead of recursing,
/// so it can stop after each piece and go on when asked.
///
/// ```text
///          root            stack: [ root's children still to visit,
///         /    \                    that child's children still to visit,
///       n1      n2                  … one level per entry ]
///      /  \    /  \        leaf:  the current leaf's pieces still to visit
///     l1  l2  l3  l4
/// ```
///
/// When the current leaf runs out, the deepest level with children left
/// gives the next child, and the walk goes down its leftmost path to
/// the next leaf. Levels with nothing left are popped. Memory: one
/// slice iterator per level, O(depth); no allocation per piece.
pub(super) struct Pieces<'a> {
    stack: Vec<slice::Iter<'a, Child>>,
    leaf: slice::Iter<'a, Piece>,
}

impl<'a> Pieces<'a> {
    /// All pieces, from the first one.
    pub(super) fn new(root: &'a Node) -> Self {
        let mut pieces = Self::empty();
        pieces.descend(root);
        pieces
    }

    /// An iterator that yields nothing.
    pub(super) fn empty() -> Self {
        Self {
            stack: Vec::new(),
            leaf: [].iter(),
        }
    }

    /// The pieces from the one containing byte `offset` to the end, and
    /// the offset inside that first piece. Requires `offset` < the
    /// document length.
    ///
    /// Seeks like `PieceTree::locate`, but at each internal node pushes
    /// the children to the *right* of the one it enters: exactly what is
    /// left to visit after that child. From there `next` goes on as if
    /// the walk had started at the first piece and come this far.
    fn from_offset(root: &'a Node, mut offset: usize) -> (Self, usize) {
        let mut pieces = Self::empty();
        let mut node = root;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Right);
                    pieces.stack.push(children[index + 1..].iter());
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(leaf) => {
                    let (index, inner) = find_entry(leaf, offset, |p| p.len, Bias::Right);
                    pieces.leaf = leaf[index..].iter();
                    return (pieces, inner);
                }
            }
        }
    }

    /// Go down the leftmost path from `node` to a leaf, pushing the
    /// remaining children of every internal node on the way.
    fn descend(&mut self, mut node: &'a Node) {
        loop {
            match node {
                Node::Internal(children) => {
                    let mut rest = children.iter();
                    let first = rest.next().expect("internal nodes have children");
                    self.stack.push(rest);
                    node = &first.node;
                }
                Node::Leaf(pieces) => {
                    self.leaf = pieces.iter();
                    return;
                }
            }
        }
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = &'a Piece;

    fn next(&mut self) -> Option<&'a Piece> {
        loop {
            if let Some(piece) = self.leaf.next() {
                return Some(piece);
            }
            // The leaf is done: move to the next child of the deepest
            // level that has one. An empty stack means the walk is over.
            let level = self.stack.last_mut()?;
            match level.next() {
                Some(child) => self.descend(&child.node),
                None => {
                    self.stack.pop();
                }
            }
        }
    }
}
