//! Walking the piece tree in both directions, for the `Scanner`.
//!
//! The forward-only `Pieces` walk keeps, per level, an iterator over the
//! siblings still to come, and an iterator forgets what it has yielded.
//! `Walk` keeps a *path* instead: per level, the children and which one
//! it is in. From a path it can step to either neighbour.
//!
//! ```text
//!                  root  [ A | B | C ]            path[0] = (root's children, 1)
//!                              │
//!              B  [ B0 | B1 | B2 | B3 ]           path[1] = (B's children, 2)
//!                              │
//!     B2 (leaf)  [ p0 | p1 | p2 | p3 ]            leaf = B2's pieces, index = 3
//! ```

// Used by the `Scanner`, the next step; until then only by the tests.
#![allow(dead_code)]

use arrayvec::ArrayVec;

use super::{find_entry, Child, Node, PieceTree};
use crate::text::piece::Piece;
use crate::text::position::Bias;

/// The deepest tree a walk can go down. With at least `MIN_ENTRIES`
/// children per node (2 in tests, 8 otherwise), 32 levels hold 2³²
/// pieces even in tests: far more than any test makes, and more than
/// memory holds at the release width. `grow_root` checks it in debug
/// builds; `descend` would panic rather than go wrong.
pub(super) const DEPTH: usize = 32;

/// A position at one piece of the tree, which can step to the piece
/// before or after it.
///
/// Stepping inside a leaf is O(1). Crossing to another leaf climbs to the
/// nearest level that has a sibling on that side, and goes down its
/// leftmost (or rightmost) branch: O(1) amortized over a long walk in
/// one direction, since a level changes only every few dozen pieces of
/// the one below it. Going back and forth across a boundary high in the
/// tree climbs the whole depth each time, O(depth); motions don't do
/// that.
pub(super) struct Walk<'a> {
    /// From the root down: the children of each internal node on the way
    /// and the index of the one the walk is in.
    path: ArrayVec<(&'a [Child], usize), DEPTH>,
    /// The pieces of the current leaf.
    leaf: &'a [Piece],
    /// The current piece in `leaf`. `leaf` is empty only in an empty
    /// document, which has no pieces at all.
    index: usize,
    /// The document offset where the current piece starts.
    start: usize,
}

impl PieceTree {
    /// A walk at the piece that holds `offset`, and `offset`'s position
    /// inside that piece. At a boundary between pieces that is the piece
    /// starting there (as `locate`); at the end of the document, the last
    /// piece, with the position at its end. `offset <= self.len()`.
    pub(super) fn walk(&self, offset: usize) -> (Walk<'_>, usize) {
        debug_assert!(offset <= self.len(), "walk: offset {offset} past the end");
        let mut walk = Walk { path: ArrayVec::new(), leaf: &[], index: 0, start: 0 };
        // At the end no piece starts at `offset`: lean left, onto the
        // end of the last piece.
        let bias = if offset < self.len() { Bias::Right } else { Bias::Left };
        let mut node = &*self.root;
        let mut inner = offset;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, rest) = find_entry(children, inner, |c| c.metrics.bytes, bias);
                    walk.start += inner - rest;
                    walk.push(children, index);
                    node = &children[index].node;
                    inner = rest;
                }
                Node::Leaf(pieces) => {
                    walk.leaf = pieces;
                    if !pieces.is_empty() {
                        let (index, rest) = find_entry(pieces, inner, |p| p.len, bias);
                        walk.index = index;
                        walk.start += inner - rest;
                        inner = rest;
                    }
                    return (walk, inner);
                }
            }
        }
    }
}

impl<'a> Walk<'a> {
    /// The current piece; `None` only in an empty document.
    pub(super) fn piece(&self) -> Option<&'a Piece> {
        self.leaf.get(self.index)
    }

    /// The document offset where the current piece starts.
    pub(super) fn start(&self) -> usize {
        self.start
    }

    /// Step to the next piece and return it, or return `None` (and stay)
    /// at the last one.
    pub(super) fn next_piece(&mut self) -> Option<&'a Piece> {
        let old = self.piece()?;
        if self.index + 1 < self.leaf.len() {
            self.index += 1;
        } else {
            // The deepest level with a child to the right; none: the end.
            let level = self.path.iter().rposition(|&(children, i)| i + 1 < children.len())?;
            self.path.truncate(level + 1);
            let (children, i) = &mut self.path[level];
            *i += 1;
            let node = &children[*i].node;
            self.descend(node, Side::Leftmost);
        }
        self.start += old.len;
        self.piece()
    }

    /// Step to the previous piece and return it, or return `None` (and
    /// stay) at the first one.
    pub(super) fn prev_piece(&mut self) -> Option<&'a Piece> {
        self.piece()?;
        if self.index > 0 {
            self.index -= 1;
        } else {
            // The deepest level with a child to the left; none: the start.
            let level = self.path.iter().rposition(|&(_, i)| i > 0)?;
            self.path.truncate(level + 1);
            let (children, i) = &mut self.path[level];
            *i -= 1;
            let node = &children[*i].node;
            self.descend(node, Side::Rightmost);
        }
        let new = self.piece().expect("a leaf below the root has pieces");
        self.start -= new.len;
        Some(new)
    }

    /// Go down from `node` to its first (or last) piece, recording the
    /// path.
    fn descend(&mut self, mut node: &'a Node, side: Side) {
        loop {
            match node {
                Node::Internal(children) => {
                    let index = match side {
                        Side::Leftmost => 0,
                        Side::Rightmost => children.len() - 1,
                    };
                    self.push(children, index);
                    node = &children[index].node;
                }
                Node::Leaf(pieces) => {
                    self.leaf = pieces;
                    self.index = match side {
                        Side::Leftmost => 0,
                        Side::Rightmost => pieces.len() - 1,
                    };
                    return;
                }
            }
        }
    }

    fn push(&mut self, children: &'a [Child], index: usize) {
        self.path
            .try_push((children, index))
            .expect("the tree is no deeper than DEPTH (checked in grow_root)");
    }
}

/// Which branch `descend` takes at every level.
#[derive(Clone, Copy)]
enum Side {
    Leftmost,
    Rightmost,
}
