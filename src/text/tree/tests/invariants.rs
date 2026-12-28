//! The invariant checker catches broken trees.

use super::*;

#[test]
fn fresh_trees_pass_the_checker() {
    PieceTree::new().check_invariants();
    PieceTree::from_str("héllo\nwörld").check_invariants();
}

#[test]
#[should_panic(expected = "child metrics out of sync")]
fn checker_catches_stale_metrics() {
    let mut tree = PieceTree::from_str("abcdef");
    let children = vec![leaf_child(&tree, 0..3), leaf_child(&tree, 3..6)];
    tree.root = Arc::new(Node::Internal(children.into_iter().collect()));
    tree.check_invariants(); // fine so far
    let Node::Internal(children) = Arc::make_mut(&mut tree.root) else {
        unreachable!()
    };
    children[0].metrics.bytes += 1;
    children[1].metrics.bytes -= 1; // the total still matches
    tree.check_invariants();
}

#[test]
#[should_panic(expected = "node with 1 entries")]
fn checker_catches_an_underfull_node() {
    let mut tree = PieceTree::from_str("abcd");
    let children = vec![leaf_child(&tree, 0..3), leaf_child(&tree, 3..4)];
    tree.root = Arc::new(Node::Internal(children.into_iter().collect()));
    tree.check_invariants();
}

#[test]
#[should_panic(expected = "leaves at different depths")]
fn checker_catches_uneven_leaves() {
    // root ─┬─ leaf "ab"              (depth 2)
    //       └─ node ─┬─ leaf "cd"     (depth 3)
    //                └─ leaf "ef"
    let mut tree = PieceTree::from_str("abcdef");
    let inner = vec![leaf_child(&tree, 2..4), leaf_child(&tree, 4..6)];
    let deep = Child {
        metrics: inner.iter().map(|c| c.metrics).sum(),
        node: Arc::new(Node::Internal(inner.into_iter().collect())),
    };
    tree.root = Arc::new(Node::Internal([leaf_child(&tree, 0..2), deep].into_iter().collect()));
    tree.check_invariants();
}
