//! The B-tree's nodes: entries kept inline, splitting when full,
//! merging or borrowing when too small, and the metrics that let a walk
//! skip whole subtrees.

use std::sync::Arc;

use arrayvec::ArrayVec;

use super::metrics::Metrics;
use crate::text::buffer::Buffer;
use crate::text::piece::Piece;
use crate::text::position::Bias;

/// The most entries a node holds: pieces in a leaf, children in an
/// internal node. A node that would get more splits in two.
///
/// Tests use 4: deep trees from a few dozen pieces, so splits and merges
/// run all the time. Other builds use a value tuned with benchmarks.
#[cfg(test)]
pub(super) const MAX_ENTRIES: usize = 4;
#[cfg(not(test))]
pub(super) const MAX_ENTRIES: usize = 16;

/// The fewest entries a node holds, except the root. A node that would
/// get fewer borrows from a neighbour or merges with it.
///
/// Half of `MAX_ENTRIES`, so that splitting a full node (plus the one
/// entry that overflowed it) gives two nodes that are both big enough,
/// and merging two too-small nodes gives one that isn't too big.
pub(super) const MIN_ENTRIES: usize = MAX_ENTRIES / 2;

/// Room for entries in a node: more than `MAX_ENTRIES`, because an edit
/// overfills a node for a moment before it is fixed:
///
/// - an insert inside a piece adds two pieces to a leaf (left + new +
///   right), then the leaf splits (`split_if_overfull`): `MAX + 2`,
/// - `rebalance` merges a node with fewer than `MIN_ENTRIES` entries
///   into a neighbour, then splits the result: up to `MAX + MIN - 1`.
///
/// `MAX + MIN` covers both (`MIN` is at least 2). Too little room would
/// panic in `ArrayVec`, never corrupt memory.
const CAPACITY: usize = MAX_ENTRIES + MIN_ENTRIES;

/// A node's entries, stored inline in the node: one allocation per
/// node (its `Arc`) instead of two (the `Arc` and a `Vec`'s buffer), and
/// walking from a node to its entries is one pointer hop, not two.
pub(super) type Entries<T> = ArrayVec<T, CAPACITY>;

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
pub(super) enum Node {
    /// `MIN_ENTRIES..=MAX_ENTRIES` pieces, in document order.
    Leaf(Entries<Piece>),
    /// `MIN_ENTRIES..=MAX_ENTRIES` children, in document order.
    Internal(Entries<Child>),
}

impl Node {
    /// Put the piece `new` at `offset` (relative to this node), and add
    /// `added` (the new text's metrics) to every child on the way down.
    ///
    /// Boundaries go left (`Bias::Left`): at the end of a piece, the walk
    /// goes into that piece, not into the one after it, possibly in
    /// another leaf. So the piece before the insert point is always at
    /// hand, and typing can extend it instead of adding a piece. The
    /// only offset that lands at the *start* of a piece is 0.
    ///
    /// ```text
    /// at the end of a piece:   [ab] + "c", extends if "c" follows "ab" in its buffer:
    ///                          [abc]      otherwise:  [ab] [c]
    /// inside a piece:          [abcd], insert "x" at 2:  [ab] [x] [cd]
    /// at offset 0:             [ab], insert "x":         [x] [ab]
    /// ```
    ///
    /// Returns the sibling this node split off if it got too many
    /// entries (see `split_if_overfull`). `buffers` is for its metrics.
    ///
    /// `Arc::make_mut` gives a mutable child, copying it first only if
    /// another tree still shares it.
    pub(super) fn insert(
        &mut self,
        offset: usize,
        new: Piece,
        added: Metrics,
        buffers: &[Buffer],
    ) -> Option<Child> {
        match self {
            Node::Internal(children) => {
                let (index, inner) =
                    find_entry(children, offset, |c| c.metrics.bytes, Bias::Left);
                let child = &mut children[index];
                child.metrics += added;
                let sibling = Arc::make_mut(&mut child.node).insert(inner, new, added, buffers)?;
                put_sibling(children, index, sibling);
            }
            Node::Leaf(pieces) if pieces.is_empty() => {
                pieces.push(new); // only the root of an empty document
            }
            Node::Leaf(pieces) => {
                let (index, inner) = find_entry(pieces, offset, |p| p.len, Bias::Left);
                let piece = pieces[index];
                if inner == piece.len {
                    // At the end of `piece`: extend it if the new text
                    // was appended right after it in the same buffer.
                    if piece.buffer == new.buffer && piece.end() == new.start {
                        pieces[index].extend(&new);
                    } else {
                        pieces.insert(index + 1, new);
                    }
                } else if inner == 0 {
                    pieces.insert(index, new); // offset 0
                } else {
                    // Inside `piece`: split it into left + new + right.
                    let (left, right) = piece.split(&buffers[piece.buffer.index()], inner);
                    pieces[index] = left;
                    pieces.insert(index + 1, new);
                    pieces.insert(index + 2, right);
                }
            }
        }
        self.split_if_overfull()
    }

    /// One round of `PieceTree::delete`: remove the bytes from `start`
    /// up to `end` (relative to this node) that lie in the leaf holding
    /// `start`, and return the metrics of what was removed. Every child
    /// on the way down shrinks by exactly that.
    ///
    /// Requires `start < end` and `start` < this node's bytes. `end` may
    /// lie past this node; the part beyond it is left for later rounds.
    ///
    /// A cut inside one piece leaves one piece more, so like `insert`
    /// this may split the leaf and return a sibling, all the way up.
    ///
    /// A leaf that ends up with too few pieces (even none) is fixed by
    /// its parent, together with a neighbour (see `rebalance`); the
    /// parent may then be too small in turn, and so on up.
    pub(super) fn delete(
        &mut self,
        start: usize,
        end: usize,
        buffers: &[Buffer],
    ) -> (Metrics, Option<Child>) {
        let removed = match self {
            Node::Internal(children) => {
                // `start` goes right: the child holding the first byte
                // to delete, not the one ending there.
                let (index, inner) =
                    find_entry(children, start, |c| c.metrics.bytes, Bias::Right);
                let child = &mut children[index];
                // Only what lies in this child; later rounds do the rest.
                let inner_end = (inner + (end - start)).min(child.metrics.bytes);
                let (removed, sibling) =
                    Arc::make_mut(&mut child.node).delete(inner, inner_end, buffers);
                child.metrics -= removed;
                if let Some(sibling) = sibling {
                    put_sibling(children, index, sibling);
                } else if children[index].node.entry_count() < MIN_ENTRIES {
                    rebalance(children, index);
                }
                removed
            }
            Node::Leaf(pieces) => cut(pieces, start, end, buffers),
        };
        (removed, self.split_if_overfull())
    }

    /// If this node has more than `MAX_ENTRIES` entries, keep the left
    /// half and return the right half as a new sibling, for the parent
    /// to put next to it (see `put_sibling`).
    ///
    /// How far over can a node be? A leaf gains up to two pieces from an
    /// insert (left + new + right) and one from a delete (a cut inside a
    /// piece); an internal node gains one child. Halving `MAX_ENTRIES + 1`
    /// or `+ 2` entries gives halves of at least `MIN_ENTRIES`; the left
    /// one keeps the extra entry of an odd count.
    fn split_if_overfull(&mut self) -> Option<Child> {
        match self {
            Node::Leaf(pieces) if pieces.len() > MAX_ENTRIES => {
                let right: Entries<Piece> = pieces.drain(pieces.len().div_ceil(2)..).collect();
                Some(Child {
                    metrics: right.iter().map(piece_metrics).sum(),
                    node: Arc::new(Node::Leaf(right)),
                })
            }
            Node::Internal(children) if children.len() > MAX_ENTRIES => {
                let right: Entries<Child> = children.drain(children.len().div_ceil(2)..).collect();
                Some(Child {
                    // The sum of what the children already store.
                    metrics: right.iter().map(|c| c.metrics).sum(),
                    node: Arc::new(Node::Internal(right)),
                })
            }
            _ => None,
        }
    }

    /// Number of entries: pieces in a leaf, children in an internal node.
    pub(super) fn entry_count(&self) -> usize {
        match self {
            Node::Leaf(pieces) => pieces.len(),
            Node::Internal(children) => children.len(),
        }
    }

    /// Move all of `other`'s entries to the end of this node's.
    ///
    /// Both must be the same kind of node, which siblings always are:
    /// all leaves are at the same depth.
    pub(super) fn append(&mut self, other: Node) {
        match (self, other) {
            (Node::Leaf(pieces), Node::Leaf(more)) => pieces.extend(more),
            (Node::Internal(children), Node::Internal(more)) => children.extend(more),
            _ => unreachable!("siblings at different depths"),
        }
    }
}

/// Put `sibling`, which split off `children[index]`, right after it.
/// What moved into the sibling is no longer in the child, so the
/// child's metrics shrink by the sibling's.
fn put_sibling(children: &mut Entries<Child>, index: usize, sibling: Child) {
    children[index].metrics -= sibling.metrics;
    children.insert(index + 1, sibling);
}

/// Fix `children[index]`, which has fewer than `MIN_ENTRIES` entries,
/// together with a neighbour: the next child, or the previous one for
/// the last child. (A parent always has a second child: it had at least
/// `MIN_ENTRIES` before this round, and merging only happens below.)
///
/// The two are merged into one node, then split in half again if that
/// node is too big. Both textbook cases come out of this:
///
/// ```text
/// merge:   [a] + [b c]        → [a b c]             (≤ MAX_ENTRIES: one node,
///                                                    the parent loses a child)
/// borrow:  [a] + [b c d e]    → [a b c] [d e]       (> MAX_ENTRIES: two nodes,
///                                                    the neighbour lent one)
/// ```
///
/// The neighbour has at least `MIN_ENTRIES`, so the merged node does
/// too; and halves of more than `MAX_ENTRIES` have at least
/// `MIN_ENTRIES` each. So both results are valid.
fn rebalance(children: &mut Entries<Child>, index: usize) {
    let left_index = if index + 1 < children.len() { index } else { index - 1 };
    let right = children.remove(left_index + 1);
    let left = children.remove(left_index);
    let metrics = left.metrics + right.metrics;
    // Own the nodes: moves them out of their `Arc` if nothing else
    // shares them, clones them otherwise.
    let mut merged = Arc::unwrap_or_clone(left.node);
    merged.append(Arc::unwrap_or_clone(right.node));
    let sibling = merged.split_if_overfull();
    let merged_metrics = match &sibling {
        Some(sibling) => metrics - sibling.metrics,
        None => metrics,
    };
    children.insert(
        left_index,
        Child {
            metrics: merged_metrics,
            node: Arc::new(merged),
        },
    );
    if let Some(sibling) = sibling {
        children.insert(left_index + 1, sibling);
    }
}

/// An internal node's link to one child, with the child's metrics.
///
/// `Arc` so that nodes can be shared between versions of the tree:
/// cloning a tree only clones the root's `Arc`, and an edit copies just
/// the nodes on its path (`Arc::make_mut`). Not possible yet: the tree
/// is not `Clone` and its buffers are not shared (see "Snapshots and
/// `Arc`" in docs/design/text.md).
#[derive(Debug, Clone)]
pub(super) struct Child {
    pub(super) metrics: Metrics,
    pub(super) node: Arc<Node>,
}

/// Remove bytes `start..end` (relative to the leaf) from a leaf's
/// pieces, in place, and return the metrics of what was removed. Each
/// piece keeps what lies outside the range: all of it, a left part, a
/// right part, both (a cut inside one piece), or nothing.
///
/// ```text
/// [ab] [cdef] [gh], cut 3..7:   [ab] [c] [h]
/// [abcdef],         cut 2..4:   [ab] [ef]     (one piece more)
/// ```
///
/// `end` may lie past the leaf: everything from `start` on goes then.
///
/// Only the pieces the range touches are looked at after the first
/// one: the pieces before it are skipped by their length, the ones
/// after it are only moved left once, when whole pieces disappear. The
/// removed metrics are summed from the touched pieces, so the leaf's
/// metrics need no recount.
///
/// Requires `start < end` and `start` < the leaf's bytes: an empty cut
/// inside a piece would split it for nothing.
fn cut(pieces: &mut Entries<Piece>, start: usize, end: usize, buffers: &[Buffer]) -> Metrics {
    debug_assert!(start < end);
    // The first piece that ends after `start`: the first one touched.
    let mut index = 0;
    let mut piece_start = 0;
    while piece_start + pieces[index].len <= start {
        piece_start += pieces[index].len;
        index += 1;
    }

    let piece = pieces[index];
    let piece_end = piece_start + piece.len;
    let buffer = &buffers[piece.buffer.index()];
    if piece_start < start && end < piece_end {
        // Inside one piece: it splits into what is left on each side.
        let left = piece.slice(buffer, 0..start - piece_start);
        let right = piece.slice(buffer, end - piece_start..piece.len);
        pieces[index] = left;
        pieces.insert(index + 1, right);
        return piece_metrics(&piece) - piece_metrics(&left) - piece_metrics(&right);
    }

    let mut removed = Metrics::default();
    if piece_start < start {
        // The range starts inside this piece: keep its left part.
        let left = piece.slice(buffer, 0..start - piece_start);
        removed += piece_metrics(&piece) - piece_metrics(&left);
        pieces[index] = left;
        piece_start = piece_end;
        index += 1;
    }
    // Whole pieces inside the range go.
    let first_gone = index;
    while index < pieces.len() && piece_start + pieces[index].len <= end {
        removed += piece_metrics(&pieces[index]);
        piece_start += pieces[index].len;
        index += 1;
    }
    if index < pieces.len() && piece_start < end {
        // The range ends inside this piece: keep its right part.
        let piece = pieces[index];
        let right = piece.slice(&buffers[piece.buffer.index()], end - piece_start..piece.len);
        removed += piece_metrics(&piece) - piece_metrics(&right);
        pieces[index] = right;
    }
    pieces.drain(first_gone..index);
    removed
}

/// The metrics of one piece: its length and its stored line breaks.
/// O(1): the piece counted its `\n`s when it was made.
pub(super) fn piece_metrics(piece: &Piece) -> Metrics {
    Metrics {
        bytes: piece.len,
        line_breaks: piece.line_breaks(),
    }
}

/// Find the entry containing `offset` in a node's entries, where `size`
/// says how much of the offset each entry covers. Returns the entry's
/// index and the offset inside it.
///
/// `bias` says where an offset on a boundary between two entries goes:
/// - `Right`: to the entry that starts there (`offset < size`). For
///   reading: the piece at the offset. Requires `offset` < total size.
/// - `Left`: to the entry that ends there (`offset <= size`), so the
///   inner offset equals that entry's size. For inserting: the piece
///   before the offset, which typing can extend. Requires `offset` <=
///   total size and at least one entry.
///
/// The same scan works for pieces and for children, by their bytes
/// (seeking an offset) or their line breaks (`line_start`). The caller
/// checks the bounds; an offset past the end is a bug.
pub(super) fn find_entry<T>(
    entries: &[T],
    mut offset: usize,
    size: impl Fn(&T) -> usize,
    bias: Bias,
) -> (usize, usize) {
    for (index, entry) in entries.iter().enumerate() {
        let size = size(entry);
        let inside = match bias {
            Bias::Left => offset <= size,
            Bias::Right => offset < size,
        };
        if inside {
            return (index, offset);
        }
        offset -= size;
    }
    unreachable!("offset past the end of the node's entries");
}
