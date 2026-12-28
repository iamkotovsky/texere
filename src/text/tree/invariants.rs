//! The tree's invariants, checked by the tests after every operation.



use super::metrics::Metrics;
use super::node::{piece_metrics, Node, MAX_ENTRIES, MIN_ENTRIES};
use super::PieceTree;
use crate::change::TextSource;

impl PieceTree {
    /// Panics if an invariant is broken. For tests.
    ///
    /// - buffers: `newlines` in sync with `text`; lanes point to add
    ///   buffers that exist,
    /// - shape: all leaves at the same depth; every node but the root has
    ///   `MIN_ENTRIES..=MAX_ENTRIES` entries; a root leaf at most
    ///   `MAX_ENTRIES`, a root internal node `2..=MAX_ENTRIES`,
    /// - pieces: non-empty, inside their buffer, on char boundaries, with
    ///   the right count of line breaks,
    /// - metrics: every stored metrics (each `Child`'s and the tree's)
    ///   equals the metrics recomputed from the pieces below it.
    #[cfg(test)]
    pub(super) fn check_invariants(&self) {
        for buffer in &self.buffers {
            let actual: Vec<usize> = buffer.text.match_indices('\n').map(|(i, _)| i).collect();
            assert_eq!(buffer.newlines, actual, "newlines out of sync with text");
        }
        for lane in &self.lanes {
            let index = lane.index();
            assert!(index > 0 && index < self.buffers.len(), "bad lane {lane:?}");
        }
        let mut leaf_depths = Vec::new();
        let metrics = self.check_node(&self.root, 1, true, &mut leaf_depths);
        assert_eq!(self.metrics, metrics, "tree metrics out of sync");
        assert!(
            leaf_depths.windows(2).all(|w| w[0] == w[1]),
            "leaves at different depths: {leaf_depths:?}"
        );
    }

    /// `check_invariants` for one node at `depth` (the root is at 1):
    /// checks it and everything below it, records the depth of every
    /// leaf, and returns the node's metrics, recomputed from its pieces.
    #[cfg(test)]
    pub(super) fn check_node(
        &self,
        node: &Node,
        depth: usize,
        is_root: bool,
        leaf_depths: &mut Vec<usize>,
    ) -> Metrics {
        let entries = match node {
            Node::Leaf(pieces) => pieces.len(),
            Node::Internal(children) => children.len(),
        };
        let allowed = match (node, is_root) {
            (_, false) => MIN_ENTRIES..=MAX_ENTRIES,
            (Node::Leaf(_), true) => 0..=MAX_ENTRIES,
            (Node::Internal(_), true) => 2..=MAX_ENTRIES,
        };
        assert!(
            allowed.contains(&entries),
            "node with {entries} entries at depth {depth} (root: {is_root})"
        );

        let mut metrics = Metrics::default();
        match node {
            Node::Leaf(pieces) => {
                leaf_depths.push(depth);
                for piece in pieces {
                    assert!(piece.len > 0, "empty piece {piece:?}");
                    let text = &self.buffers[piece.buffer.index()].text;
                    assert!(piece.end() <= text.len(), "piece {piece:?} past buffer end");
                    assert!(text.is_char_boundary(piece.start), "{piece:?} start");
                    assert!(text.is_char_boundary(piece.end()), "{piece:?} end");
                    let line_breaks = self.buffers[piece.buffer.index()]
                        .newlines_in(piece.start..piece.end())
                        .len();
                    assert_eq!(piece.line_breaks(), line_breaks, "stale line breaks in {piece:?}");
                    metrics += piece_metrics(piece);
                }
            }
            Node::Internal(children) => {
                for child in children {
                    let actual = self.check_node(&child.node, depth + 1, false, leaf_depths);
                    assert_eq!(child.metrics, actual, "child metrics out of sync at depth {depth}");
                    metrics += actual;
                }
            }
        }
        metrics
    }
}
