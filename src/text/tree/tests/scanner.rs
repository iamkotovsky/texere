//! Walks and scanners.

use super::*;

#[test]
fn an_empty_tree_has_nothing_to_walk() {
    let tree = PieceTree::new();
    let (mut walk, inner) = tree.walk(0);
    assert_eq!((walk.piece(), inner), (None, 0));
    assert_eq!(walk.next_piece(), None);
    assert_eq!(walk.prev_piece(), None);
}

#[test]
fn a_walk_starts_at_the_piece_holding_the_offset() {
    let tree = tree_with_cuts("Hello, world", &[2, 5, 6]); // "He" "llo" "," " world"
    let at = |offset| {
        let (walk, inner) = tree.walk(offset);
        (walk_at(&tree, &walk).unwrap(), inner)
    };
    assert_eq!(at(0), ((0, "He"), 0));
    assert_eq!(at(3), ((2, "llo"), 1));
    assert_eq!(at(5), ((5, ","), 0)); // a boundary: the piece starting there
    assert_eq!(at(12), ((6, " world"), 6)); // the end: the end of the last piece
}

#[test]
fn a_walk_visits_every_piece_of_a_deep_tree_both_ways() {
    let (text, tree) = one_piece_per_char(40);
    assert!(depth(&tree.root) >= 3);
    let pieces = starts_and_pieces(&tree);
    for offset in 0..=text.len() {
        let first = offset.min(text.len() - 1);
        // Forward to the end, then past it.
        let (mut walk, _) = tree.walk(offset);
        let mut seen = vec![walk_at(&tree, &walk).unwrap()];
        while walk.next_piece().is_some() {
            seen.push(walk_at(&tree, &walk).unwrap());
        }
        assert_eq!(seen, pieces[first..], "forward from {offset}");
        assert_eq!(walk_at(&tree, &walk), pieces.last().copied()); // stayed at the end
        // Backward to the start, then past it.
        let (mut walk, _) = tree.walk(offset);
        let mut seen = vec![walk_at(&tree, &walk).unwrap()];
        while walk.prev_piece().is_some() {
            seen.push(walk_at(&tree, &walk).unwrap());
        }
        seen.reverse();
        assert_eq!(seen, pieces[..=first], "backward from {offset}");
        assert_eq!(walk_at(&tree, &walk), pieces.first().copied()); // stayed at the start
    }
}

#[test]
fn a_scanner_checks_its_offset() {
    let tree = PieceTree::from_str("é!");
    assert_eq!(tree.scanner(4).unwrap_err(), PositionError::OutOfBounds { offset: 4, len: 3 });
    assert_eq!(tree.scanner(1).unwrap_err(), PositionError::NotCharBoundary(1));
    assert_eq!(tree.scanner(3).map(|s| s.offset()), Ok(3));
}

#[test]
fn an_empty_text_has_nothing_to_scan() {
    let tree = PieceTree::new();
    let mut scanner = tree.scanner(0).unwrap();
    assert_eq!((scanner.peek(), scanner.peek_back()), (None, None));
    assert_eq!((scanner.next(), scanner.prev()), (None, None));
    assert_eq!(scanner.offset(), 0);
}

#[test]
fn a_scanner_reads_across_pieces_both_ways() {
    // Multi-byte chars, one piece per char, in a deep tree.
    let text = "aé🦀b\nü€x".repeat(4);
    let cuts: Vec<usize> = char_boundaries(&text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
    let tree = tree_with_cuts(&text, &cuts);
    assert!(depth(&tree.root) >= 3);
    for offset in char_boundaries(&text) {
        let ahead: String = tree.scanner(offset).unwrap().collect();
        assert_eq!(ahead, text[offset..], "forward from {offset}");
        let mut scanner = tree.scanner(offset).unwrap();
        let behind: String = std::iter::from_fn(|| scanner.prev()).collect();
        assert_eq!(behind, text[..offset].chars().rev().collect::<String>(), "back from {offset}");
        assert_eq!(scanner.offset(), 0);
    }
}

#[test]
fn peeking_at_a_piece_edge_moves_nothing() {
    let tree = tree_with_cuts("abcd", &[2]); // "ab" "cd"
    let mut scanner = tree.scanner(2).unwrap();
    for _ in 0..3 {
        assert_eq!((scanner.peek(), scanner.peek_back()), (Some('c'), Some('b')));
        assert_eq!(scanner.offset(), 2);
    }
    assert_eq!(scanner.next(), Some('c'));
    assert_eq!(scanner.prev(), Some('c'));
    assert_eq!(scanner.prev(), Some('b'));
    assert_eq!(scanner.offset(), 1);
}
