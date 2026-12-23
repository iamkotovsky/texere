//! A piece *tree*: a B-tree whose leaves hold pieces in document order.
//!
//! Instead of keys, every internal node stores the [`Metrics`] (bytes,
//! line breaks) of each child, so finding an offset or a line skips
//! whole subtrees: O(log n) instead of the table's O(pieces).
//!
//! ```text
//!                 [ (16 bytes, 1 break) | (10 bytes, 2 breaks) ]
//!                       /                        \
//!   [ "Hello " "world\n" "fo" ]        [ "o\nbar" "\n" "baz" ]
//! ```

// The tree is built up step by step and isn't used outside its tests
// until it replaces the table; until then its unused parts would warn.
#![cfg_attr(not(test), allow(dead_code))]

mod metrics;

use std::fmt;
use std::slice;
use std::sync::Arc;

use super::buffer::{Buffer, BufferId};
use super::piece::Piece;
use metrics::Metrics;

/// The most entries a node holds: pieces in a leaf, children in an
/// internal node. A node that would get more splits in two.
///
/// Small on purpose while the tree is young: tests then build deep
/// trees from a few dozen pieces, so splits and merges run all the
/// time. To be tuned (16–32) with benchmarks.
const MAX_ENTRIES: usize = 4;

/// The fewest entries a node holds, except the root. A node that would
/// get fewer borrows from a neighbour or merges with it.
///
/// Half of `MAX_ENTRIES`, so that splitting a full node (plus the one
/// entry that overflowed it) gives two nodes that are both big enough,
/// and merging two too-small nodes gives one that isn't too big.
const MIN_ENTRIES: usize = MAX_ENTRIES / 2;

/// A node of the tree. All leaves are at the same depth.
///
/// The root is exempt from `MIN_ENTRIES`: a root leaf may hold
/// `0..=MAX_ENTRIES` pieces (0 for an empty document), a root internal
/// node `2..=MAX_ENTRIES` children (with one child it would be removed
/// and the child would become the root).
///
/// A node doesn't store its own metrics: its parent does, in the
/// `Child` that points to it (and the tree, for the root). That way a
/// parent reads its children's metrics without visiting them.
#[derive(Debug, Clone)]
enum Node {
    /// `MIN_ENTRIES..=MAX_ENTRIES` pieces, in document order.
    Leaf(Vec<Piece>),
    /// `MIN_ENTRIES..=MAX_ENTRIES` children, in document order.
    Internal(Vec<Child>),
}

/// An internal node's link to one child, with the child's metrics.
///
/// `Arc` so that nodes can be shared between versions of the tree:
/// cloning a tree only clones the root's `Arc`, and an edit copies just
/// the nodes on its path (`Arc::make_mut`). Not used yet, but switching
/// from `Box` later would touch every node operation.
#[derive(Debug, Clone)]
struct Child {
    metrics: Metrics,
    node: Arc<Node>,
}

/// A document as a B-tree of pieces.
///
/// Same buffers as the table: buffer 0 holds the original text, the
/// others are append-only add buffers.
#[derive(Debug)]
pub struct PieceTree {
    buffers: Vec<Buffer>,
    root: Arc<Node>,
    /// The root's metrics: the whole document's. The root has no parent
    /// `Child` to keep them in, so the tree keeps them.
    metrics: Metrics,
}

impl PieceTree {
    /// An empty document.
    pub fn new() -> Self {
        Self::from_str("")
    }

    /// A document holding `text`, which becomes the original buffer.
    ///
    /// The whole text is one piece, so the tree starts as a single leaf.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        let mut tree = Self {
            buffers: vec![Buffer::new(text)],
            root: Arc::new(Node::Leaf(Vec::new())),
            metrics: Metrics::default(),
        };
        if !text.is_empty() {
            // no empty pieces
            let piece = Piece {
                buffer: BufferId::new(0),
                start: 0,
                len: text.len(),
            };
            tree.metrics = tree.piece_metrics(&piece);
            tree.root = Arc::new(Node::Leaf(vec![piece]));
        }
        tree
    }

    /// Length of the document in bytes. O(1).
    pub fn len(&self) -> usize {
        self.metrics.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of lines: line breaks + 1. O(1).
    ///
    /// Only `\n` counts as a line break. An empty document has one empty
    /// line, and a trailing `\n` starts an empty last line: `"a\n"` has
    /// 2 lines.
    pub fn line_count(&self) -> usize {
        self.metrics.line_breaks + 1
    }

    /// The document's text as `&str` chunks, one per piece, in order.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.pieces().map(|piece| self.piece_text(piece))
    }

    /// All pieces in document order.
    fn pieces(&self) -> Pieces<'_> {
        Pieces::new(&self.root)
    }

    /// Find the piece containing `offset`, and the offset inside it.
    /// `None` for `offset >= len` (there is no piece at the end).
    ///
    /// Walks from the root down to a leaf. At each internal node it
    /// subtracts the bytes of the children it skips, so the offset
    /// becomes relative to the child it enters. O(depth · MAX_ENTRIES).
    ///
    /// Same rule as the table: an offset on a boundary belongs to the
    /// piece that starts there, so `inner == 0` means "at a boundary".
    fn locate(&self, offset: usize) -> Option<(Piece, usize)> {
        if offset >= self.len() {
            return None;
        }
        let mut node = &*self.root;
        let mut offset = offset;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) = find_entry(children, offset, |c| c.metrics.bytes);
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(pieces) => {
                    let (index, inner) = find_entry(pieces, offset, |p| p.len);
                    return Some((pieces[index], inner));
                }
            }
        }
    }

    /// The text a piece points to.
    fn piece_text(&self, piece: &Piece) -> &str {
        &self.buffers[piece.buffer.index()].text[piece.start..piece.end()]
    }

    /// The metrics of one piece: its length, and the `\n`s in its part
    /// of the buffer (a binary search in the buffer's newline list).
    fn piece_metrics(&self, piece: &Piece) -> Metrics {
        let buffer = &self.buffers[piece.buffer.index()];
        Metrics {
            bytes: piece.len,
            line_breaks: buffer.newlines_in(piece.start..piece.end()).len(),
        }
    }
}

/// Find the entry containing `offset` in a node's entries, where `size`
/// says how much of the offset each entry covers. Returns the entry's
/// index and the offset inside it.
///
/// An offset on a boundary belongs to the entry that starts there
/// (`offset < size`, not `<=`). The same scan works for children
/// (`size` = their bytes, or later their line breaks) and pieces.
///
/// Requires `offset` < total size: the caller checks the bounds, and an
/// offset past the end is a bug.
fn find_entry<T>(
    entries: &[T],
    mut offset: usize,
    size: impl Fn(&T) -> usize,
) -> (usize, usize) {
    for (index, entry) in entries.iter().enumerate() {
        let size = size(entry);
        if offset < size {
            return (index, offset);
        }
        offset -= size;
    }
    unreachable!("offset past the end of the node's entries");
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
struct Pieces<'a> {
    stack: Vec<slice::Iter<'a, Child>>,
    leaf: slice::Iter<'a, Piece>,
}

impl<'a> Pieces<'a> {
    fn new(root: &'a Node) -> Self {
        let mut pieces = Self {
            stack: Vec::new(),
            leaf: [].iter(),
        };
        pieces.descend(root);
        pieces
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

impl fmt::Display for PieceTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl Default for PieceTree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
