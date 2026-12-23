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

mod metrics;

use std::sync::Arc;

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
