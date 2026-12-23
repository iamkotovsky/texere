use super::*;

#[test]
fn empty_tree() {
    let tree = PieceTree::new();
    assert_eq!(tree.len(), 0);
    assert!(tree.is_empty());
    assert_eq!(tree.line_count(), 1);
}

#[test]
fn from_str_counts_bytes_and_lines() {
    let tree = PieceTree::from_str("héllo\nwörld\n");
    assert_eq!(tree.len(), "héllo\nwörld\n".len());
    assert!(!tree.is_empty());
    assert_eq!(tree.line_count(), 3);
}

#[test]
fn only_newline_breaks_lines() {
    assert_eq!(PieceTree::from_str("a\r\nb\rc").line_count(), 2);
}

#[test]
fn from_str_is_one_leaf_with_one_piece() {
    let tree = PieceTree::from_str("abc");
    match &*tree.root {
        Node::Leaf(pieces) => assert_eq!(pieces.len(), 1),
        Node::Internal(_) => panic!("expected a leaf"),
    }
    assert!(matches!(&*PieceTree::new().root, Node::Leaf(p) if p.is_empty()));
}
