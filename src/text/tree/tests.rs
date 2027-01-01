use std::sync::Arc;

use super::node::{piece_metrics, Child, Node, MAX_ENTRIES};
use super::*;
use crate::change::{ApplyError, Edit, Patch, TextSource};
use crate::text::buffer::BufferId;
use crate::text::piece::Piece;
use crate::text::position::{Bias, Point, PositionError};
use crate::testing::char_boundaries;

mod basics;
mod boundaries;
mod columns;
mod edit;
mod invariants;
mod lines;
mod props;
mod read;
mod scanner;

// Helpers shared by the test files.

/// A valid tree over `text`: the original buffer cut into pieces at
/// `cuts` (ascending char boundaries), grouped into leaves, then into
/// parents level by level until one root is left (see `even_groups`).
/// Builds by hand what inserts will build later, so reading can be
/// tested before editing exists.
fn tree_with_cuts(text: &str, cuts: &[usize]) -> PieceTree {
    let mut tree = PieceTree::from_str(text);
    let mut bounds = vec![0];
    bounds.extend_from_slice(cuts);
    bounds.push(text.len());
    let pieces: Vec<Piece> = bounds
        .windows(2)
        .map(|w| Piece::new(BufferId::new(0), &tree.buffers[0], w[0], w[1] - w[0]))
        .collect();
    let mut level: Vec<Child> = even_groups(&pieces)
        .into_iter()
        .map(|leaf| Child {
            metrics: leaf.iter().map(piece_metrics).sum(),
            node: Arc::new(Node::Leaf(leaf.into_iter().collect())),
        })
        .collect();
    while level.len() > 1 {
        level = even_groups(&level)
            .into_iter()
            .map(|children| Child {
                metrics: children.iter().map(|c| c.metrics).sum(),
                node: Arc::new(Node::Internal(children.into_iter().collect())),
            })
            .collect();
    }
    tree.root = level.pop().expect("at least one leaf").node;
    tree.check_invariants();
    tree
}

/// Split `items` into the fewest groups of at most `MAX_ENTRIES`, with
/// sizes differing by at most one. Plain `chunks(MAX_ENTRIES)` could
/// leave a last group below `MIN_ENTRIES` (5 items → 4 + 1); spread
/// evenly they can't be (5 → 3 + 2), as long as there are at least
/// `MIN_ENTRIES` items in all.
fn even_groups<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    let n = items.len();
    let groups = n.div_ceil(MAX_ENTRIES);
    (0..groups)
        .map(|g| items[g * n / groups..(g + 1) * n / groups].to_vec())
        .collect()
}

/// Depth of the leftmost path: 1 for a lone leaf.
fn depth(node: &Node) -> usize {
    match node {
        Node::Leaf(_) => 1,
        Node::Internal(children) => 1 + depth(&children[0].node),
    }
}

/// "abcdefg…" cut after every char: one piece per char, so 20 chars
/// give 20 pieces, 5 leaves, 2 internal nodes and a root (depth 3).
fn one_piece_per_char(len: usize) -> (String, PieceTree) {
    let text: String = (0..len)
        .map(|i| char::from(b'a' + (i % 26) as u8))
        .collect();
    let cuts: Vec<usize> = (1..len).collect();
    let tree = tree_with_cuts(&text, &cuts);
    (text, tree)
}

/// A child holding a leaf of one-byte pieces over `range` of buffer 0.
fn leaf_child(tree: &PieceTree, range: std::ops::Range<usize>) -> Child {
    let pieces: Vec<Piece> = range
        .map(|start| Piece::new(BufferId::new(0), &tree.buffers[0], start, 1))
        .collect();
    Child {
        metrics: pieces.iter().map(piece_metrics).sum(),
        node: Arc::new(Node::Leaf(pieces.into_iter().collect())),
    }
}

/// The number of entries in each of the root's children.
fn root_child_sizes(tree: &PieceTree) -> Vec<usize> {
    match &*tree.root {
        Node::Internal(children) => children.iter().map(|c| c.node.entry_count()).collect(),
        Node::Leaf(_) => panic!("expected an internal root"),
    }
}

fn chunks(tree: &PieceTree) -> Vec<&str> {
    tree.chunks().collect()
}

/// Each piece's start offset and text, in order: what a walk visits.
fn starts_and_pieces(tree: &PieceTree) -> Vec<(usize, &str)> {
    let mut start = 0;
    tree.chunks()
        .map(|chunk| {
            let at = start;
            start += chunk.len();
            (at, chunk)
        })
        .collect()
}

/// Where a walk is, as (start offset, piece text).
fn walk_at<'a>(tree: &'a PieceTree, walk: &super::scanner::Walk<'a>) -> Option<(usize, &'a str)> {
    walk.piece().map(|piece| (walk.start(), tree.piece_text(piece)))
}
