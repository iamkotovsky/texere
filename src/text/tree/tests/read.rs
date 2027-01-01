//! Finding pieces and reading chunks and slices.

use std::borrow::Cow;

use super::*;

#[test]
fn locate_finds_every_offset() {
    let text = "Hello world\nfoo\nbar\nbaz";
    let cuts = [2, 6, 11, 12, 14, 16, 19];
    let tree = tree_with_cuts(text, &cuts);
    for offset in 0..text.len() {
        let (piece, inner) = tree.locate(offset).unwrap();
        // One buffer and pieces in order: the piece's buffer position is
        // the document offset.
        assert_eq!(piece.start + inner, offset, "offset {offset}");
        assert!(inner < piece.len, "offset {offset}");
        assert_eq!(inner == 0, offset == 0 || cuts.contains(&offset));
    }
}

#[test]
fn locate_at_and_past_the_end_is_none() {
    let tree = tree_with_cuts("Hello world\nfoo\nbar\nbaz", &[2, 6, 11, 12, 14, 16, 19]);
    assert_eq!(tree.locate(tree.len()), None);
    assert_eq!(tree.locate(tree.len() + 1), None);
    assert_eq!(PieceTree::new().locate(0), None);
}

#[test]
fn locate_in_a_single_leaf() {
    let tree = PieceTree::from_str("abc");
    let (piece, inner) = tree.locate(2).unwrap();
    assert_eq!((piece.start, piece.len, inner), (0, 3, 2));
}

#[test]
fn chunks_of_an_empty_tree() {
    assert_eq!(PieceTree::new().chunks().count(), 0);
    assert_eq!(PieceTree::new().to_string(), "");
}

#[test]
fn chunks_of_a_single_leaf() {
    let tree = PieceTree::from_str("héllo");
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["héllo"]);
}

#[test]
fn chunks_follow_the_pieces_in_order() {
    let text = "Hello world\nfoo\nbar\nbaz";
    let tree = tree_with_cuts(text, &[2, 6, 11, 12, 14, 16, 19]);
    assert_eq!(depth(&tree.root), 2);
    let chunks: Vec<&str> = tree.chunks().collect();
    assert_eq!(
        chunks,
        ["He", "llo ", "world", "\n", "fo", "o\n", "bar", "\nbaz"]
    );
    assert_eq!(tree.to_string(), text);
}

#[test]
fn chunks_walk_deep_trees() {
    // Depth 3 and 4: the walk has to pop finished levels and come back
    // up more than one level between two leaves.
    for len in [20, 70] {
        let (text, tree) = one_piece_per_char(len);
        assert!(depth(&tree.root) >= 3);
        assert_eq!(tree.chunks().count(), len);
        assert_eq!(tree.to_string(), text);
    }
}

#[test]
fn locate_in_a_deep_tree() {
    let (text, tree) = one_piece_per_char(70);
    for offset in 0..text.len() {
        let (piece, inner) = tree.locate(offset).unwrap();
        assert_eq!((piece.start, piece.len, inner), (offset, 1, 0));
    }
}

/// "> hello, world!" as [> ][hello][,][ world][!]
fn five_pieces() -> PieceTree {
    let mut tree = PieceTree::from_str("hello world");
    tree.insert(5, ",").unwrap();
    tree.insert(0, "> ").unwrap();
    tree.insert(tree.len(), "!").unwrap();
    assert_eq!(chunks(&tree), ["> ", "hello", ",", " world", "!"]);
    tree
}

fn chunks_in(tree: &PieceTree, range: std::ops::Range<usize>) -> Vec<&str> {
    tree.chunks_in(range).unwrap().collect()
}

#[test]
fn chunks_in_cuts_first_and_last_piece() {
    let tree = five_pieces();
    assert_eq!(chunks_in(&tree, 3..10), ["ello", ",", " w"]);
    assert_eq!(tree.slice(3..10), Ok("ello, w".to_string()));
}

#[test]
fn chunks_in_inside_one_piece() {
    let tree = five_pieces();
    assert_eq!(chunks_in(&tree, 3..5), ["el"]);
}

#[test]
fn chunks_in_on_piece_boundaries() {
    let tree = five_pieces();
    // 2..8 is exactly [hello][,]: no cutting, [ world] not touched.
    assert_eq!(chunks_in(&tree, 2..8), ["hello", ","]);
}

#[test]
fn chunks_in_whole_document() {
    let tree = five_pieces();
    assert_eq!(chunks_in(&tree, 0..tree.len()), chunks(&tree));
}

#[test]
fn empty_ranges_have_no_chunks() {
    let tree = five_pieces();
    assert_eq!(chunks_in(&tree, 2..2), Vec::<&str>::new()); // at a boundary
    assert_eq!(chunks_in(&tree, 4..4), Vec::<&str>::new()); // inside a piece
    assert_eq!(tree.slice(4..4), Ok(String::new()));
}

#[test]
fn text_in_borrows_from_one_piece_and_joins_several() {
    let tree = five_pieces();
    assert!(matches!(tree.text_in(3..5), Ok(Cow::Borrowed("el"))));
    assert!(matches!(tree.text_in(2..7), Ok(Cow::Borrowed("hello")))); // exactly a piece
    assert!(matches!(tree.text_in(4..4), Ok(Cow::Borrowed(""))));
    assert!(matches!(tree.text_in(3..10), Ok(Cow::Owned(text)) if text == "ello, w"));
    // Its errors are `slice`'s.
    let tree = PieceTree::from_str("é!");
    assert_eq!(tree.text_in(0..4), Err(PositionError::OutOfBounds { offset: 4, len: 3 }));
    assert_eq!(tree.text_in(1..3), Err(PositionError::NotCharBoundary(1)));
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn slice_errors() {
    let tree = PieceTree::from_str("é!");
    assert_eq!(
        tree.slice(2..1),
        Err(PositionError::ReversedRange { start: 2, end: 1 })
    );
    assert_eq!(
        tree.slice(0..4),
        Err(PositionError::OutOfBounds { offset: 4, len: 3 })
    );
    assert_eq!(tree.slice(1..3), Err(PositionError::NotCharBoundary(1)));
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn chunks_in_checks_ranges_like_check_range() {
    // Multi-byte chars split across pieces and leaves: every range, valid
    // or not, gets the same verdict (and the same error) as `check_range`,
    // although `chunks_in` checks its start inside its own walk.
    let text = "aé🦀b\nü€x";
    let cuts: Vec<usize> = char_boundaries(text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
    let tree = tree_with_cuts(text, &cuts);
    for start in 0..=text.len() + 1 {
        for end in 0..=text.len() + 1 {
            let range = start..end;
            let verdict = tree.chunks_in(range.clone()).map(|chunks| chunks.collect::<String>());
            match tree.check_range(&range) {
                Ok(()) => assert_eq!(verdict, Ok(text[range.clone()].to_string()), "{range:?}"),
                Err(error) => assert_eq!(verdict, Err(error), "{range:?}"),
            }
        }
    }
}

#[test]
fn every_range_of_a_deep_tree() {
    // Ranges starting and ending in different leaves and subtrees, so the
    // walk starts in the middle of the tree and climbs to go on.
    let (text, tree) = one_piece_per_char(40);
    assert!(depth(&tree.root) >= 3);
    for start in 0..=text.len() {
        for end in start..=text.len() {
            let chunks = chunks_in(&tree, start..end);
            assert_eq!(chunks.len(), end - start, "one chunk per char-piece");
            assert_eq!(chunks.concat(), &text[start..end]);
        }
    }
}
