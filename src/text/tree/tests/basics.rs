//! Building a tree, its size and lines, and compacting it.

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

#[test]
fn compact_makes_one_piece_of_a_fragmented_tree() {
    let (text, mut tree) = one_piece_per_char(20);
    tree.insert(5, "x\ny").unwrap(); // also gives the tree an add buffer
    let expected = format!("{}x\ny{}", &text[..5], &text[5..]);
    assert!(tree.chunks().count() > 20 && depth(&tree.root) > 1);

    tree.compact();
    tree.check_invariants();
    assert_eq!(tree.to_string(), expected);
    assert_eq!(tree.line_count(), 2);
    assert_eq!(tree.chunks().collect::<Vec<_>>(), [expected.as_str()]);
    assert_eq!(depth(&tree.root), 1);
    // The old original and add buffers are gone: one buffer, no lanes.
    assert_eq!(tree.buffers.len(), 1);
    assert_eq!(tree.buffers[0].text, expected);
    assert!(tree.lanes.is_empty());
}

#[test]
fn compact_an_empty_tree() {
    let mut tree = PieceTree::new();
    tree.compact();
    tree.check_invariants();
    assert!(tree.is_empty());
    assert_eq!(tree.chunks().count(), 0);
}

#[test]
fn editing_goes_on_after_compact() {
    let (_, mut tree) = one_piece_per_char(20);
    tree.compact();
    tree.insert(3, "XY").unwrap(); // splits the single piece
    tree.insert(5, "Z").unwrap(); // typing: extends "XY"
    tree.delete(0..1).unwrap();
    tree.check_invariants();
    assert_eq!(tree.to_string(), "bcXYZdefghijklmnopqrst");
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["bc", "XYZ", "defghijklmnopqrst"]);
}

#[test]
fn debug_shows_a_summary_not_the_text() {
    let mut tree = PieceTree::from_str("hello\nworld");
    tree.insert(5, ",").unwrap();
    assert_eq!(format!("{tree:?}"), "PieceTree { len: 12, lines: 2, pieces: 3, buffers: 2 }");
}
