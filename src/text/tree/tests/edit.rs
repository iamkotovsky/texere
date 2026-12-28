//! Inserts, deletes, splits and merges, patches and lanes.

use super::*;
use crate::change::Assoc;

#[test]
fn insert_into_an_empty_tree() {
    let mut tree = PieceTree::new();
    tree.insert(0, "hi\n").unwrap();
    assert_eq!(tree.to_string(), "hi\n");
    assert_eq!(tree.line_count(), 2);
    tree.check_invariants();
}

#[test]
fn insert_at_start_middle_and_end() {
    let mut tree = PieceTree::from_str("hello world");
    tree.insert(5, ",").unwrap();
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["hello", ",", " world"]);
    tree.insert(0, "> ").unwrap();
    assert_eq!(
        tree.chunks().collect::<Vec<_>>(),
        ["> ", "hello", ",", " world"]
    );
    tree.insert(tree.len(), "!").unwrap();
    assert_eq!(tree.to_string(), "> hello, world!");
    tree.check_invariants();
}

#[test]
fn typing_extends_the_last_piece() {
    let mut tree = PieceTree::from_str("ab");
    for (i, c) in ["x", "y", "z"].into_iter().enumerate() {
        tree.insert(1 + i, c).unwrap();
    }
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["a", "xyz", "b"]);
}

#[test]
fn insert_in_a_deep_tree_updates_every_level() {
    let (mut text, mut tree) = one_piece_per_char(70);
    // Offsets on leaf and node boundaries (4, 16, 64 with MAX_ENTRIES 4)
    // and inside them; plus newlines, to check the line-break sums.
    for offset in [0, 4, 16, 17, 64, 33, 70] {
        tree.insert(offset, "<\n>").unwrap();
        text.insert_str(offset, "<\n>");
        assert_eq!(tree.to_string(), text);
        tree.check_invariants();
    }
    assert_eq!(tree.line_count(), 8);
}

#[test]
fn insert_at_a_boundary_extends_the_piece_before_it() {
    // Typing at the end of a leaf, right before the next leaf: Bias::Left
    // walks into the leaf that ends there, so the typed piece is found.
    let (_, mut tree) = one_piece_per_char(20);
    tree.insert(4, "x").unwrap();
    tree.insert(5, "y").unwrap();
    let chunks: Vec<&str> = tree.chunks().collect();
    assert_eq!(&chunks[3..6], ["d", "xy", "e"]);
}

#[test]
fn insert_rejects_bad_offsets() {
    let mut tree = PieceTree::from_str("héllo");
    assert_eq!(tree.insert(2, "x"), Err(PositionError::NotCharBoundary(2)));
    assert_eq!(
        tree.insert(7, "x"),
        Err(PositionError::OutOfBounds { offset: 7, len: 6 })
    );
    assert_eq!(tree.to_string(), "héllo");
}

#[test]
fn a_rejected_insert_in_a_deep_tree_changes_nothing() {
    // "éé" per piece (4 bytes), 20 pieces: depth 3. The char boundary is
    // only checked in the leaf, after walking down through two levels.
    let text = "é".repeat(40);
    let cuts: Vec<usize> = (1..20).map(|i| 4 * i).collect();
    let mut tree = tree_with_cuts(&text, &cuts);
    assert_eq!(depth(&tree.root), 3);
    tree.insert(8, "x").unwrap(); // so the add buffer holds something
    let expected = tree.to_string();
    let buffer_lens: Vec<usize> = tree.buffers.iter().map(|b| b.text.len()).collect();

    // After the "x" every "é" starts at an odd offset: 54 is the second
    // byte of the one at 53, in the middle of a piece.
    assert_eq!(tree.insert(54, "y"), Err(PositionError::NotCharBoundary(54)));
    assert_eq!(tree.to_string(), expected);
    tree.check_invariants(); // the metrics on the way down are unchanged
    // The appended "y" was taken back out of the add buffer...
    let after: Vec<usize> = tree.buffers.iter().map(|b| b.text.len()).collect();
    assert_eq!(after, buffer_lens);
    // ...so typing after the "x" still extends its piece.
    let pieces = tree.chunks().count();
    tree.insert(9, "z").unwrap();
    assert_eq!(tree.chunks().count(), pieces);
    assert_eq!(tree.to_string(), format!("éééé{}{}", "xz", "é".repeat(36)));
}

#[test]
fn inserting_nothing_changes_nothing() {
    let mut tree = PieceTree::from_str("abc");
    tree.insert(1, "").unwrap();
    assert_eq!(tree.chunks().count(), 1);
    assert_eq!(tree.lanes.len(), 0, "no add buffer created");
}

#[test]
fn an_overfull_root_leaf_splits_and_grows_a_root() {
    let mut tree = PieceTree::from_str("abcdefgh");
    tree.insert(1, "x").unwrap(); // [a] [x] [bcdefgh]
    assert_eq!(depth(&tree.root), 1);
    tree.insert(3, "y").unwrap(); // 5 pieces: [a] [x] [b] [y] [cdefgh]
    assert_eq!(depth(&tree.root), 2);
    match &*tree.root {
        Node::Internal(children) => {
            let sizes: Vec<usize> = children
                .iter()
                .map(|c| match &*c.node {
                    Node::Leaf(pieces) => pieces.len(),
                    Node::Internal(_) => panic!("expected leaves"),
                })
                .collect();
            assert_eq!(sizes, [3, 2]); // the left half keeps the odd piece
        }
        Node::Leaf(_) => panic!("expected a new root"),
    }
    assert_eq!(tree.to_string(), "axbycdefgh");
    tree.check_invariants();
}

#[test]
fn a_leaf_under_a_root_splits_into_the_root() {
    let mut tree = PieceTree::from_str("abcdefgh");
    tree.insert(1, "x").unwrap();
    tree.insert(3, "y").unwrap(); // root with two leaves
    tree.insert(9, "z").unwrap(); // splits [cdefgh] in the right leaf
    tree.insert(11, "w").unwrap(); // right leaf overflows
    let Node::Internal(children) = &*tree.root else {
        panic!("expected a root")
    };
    assert_eq!(children.len(), 3);
    assert_eq!(tree.to_string(), "axbycdefgzhw");
    tree.check_invariants();
}

#[test]
fn many_inserts_keep_text_metrics_and_shape_right() {
    let mut text = String::from("0123456789");
    let mut tree = PieceTree::from_str(&text);
    for i in 0..200 {
        // Spread over the document; ASCII, so every offset is a boundary.
        let offset = (i * 7919) % (text.len() + 1);
        let insert = if i % 5 == 0 { "\n" } else { "ab" };
        tree.insert(offset, insert).unwrap();
        text.insert_str(offset, insert);
    }
    assert_eq!(tree.to_string(), text);
    assert_eq!(tree.line_count(), 41);
    tree.check_invariants();
    assert!(
        depth(&tree.root) >= 4,
        "deep enough to split internal nodes"
    );
}

#[test]
fn internal_nodes_split_and_the_tree_keeps_growing() {
    // Inserting at 0 never extends a piece (there is none before it), so
    // every insert adds one piece at the far left: leaves split there,
    // then their parents, then the root, again and again.
    let mut tree = PieceTree::from_str("end");
    let mut depths = Vec::new();
    for i in 0..100 {
        tree.insert(0, if i % 2 == 0 { "a" } else { "b\n" })
            .unwrap();
        tree.check_invariants();
        depths.push(depth(&tree.root));
    }
    assert_eq!(tree.chunks().count(), 101);
    assert!(depths.windows(2).all(|w| w[1] == w[0] || w[1] == w[0] + 1));
    assert!(depths[99] >= 4, "depth {}", depths[99]);
    assert_eq!(tree.line_count(), 51);
}

#[test]
fn delete_inside_one_piece_cuts_it_in_two() {
    let mut tree = PieceTree::from_str("abcdef");
    tree.delete(2..4).unwrap();
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["ab", "ef"]);
    assert_eq!(tree.len(), 4);
    tree.check_invariants();
}

#[test]
fn delete_across_pieces_keeps_the_outer_parts() {
    let mut tree = PieceTree::from_str("> hello world!");
    tree.insert(7, ",").unwrap(); // [> hello] [,] [ world!]
    tree.delete(3..10).unwrap(); // "ello, w"
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["> h", "orld!"]);
    tree.check_invariants();
}

#[test]
fn delete_whole_pieces_and_everything() {
    let mut tree = PieceTree::from_str("ab\ncd");
    tree.insert(2, "XY").unwrap(); // [ab] [XY] [\ncd]
    tree.delete(2..4).unwrap();
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["ab", "\ncd"]);
    tree.delete(0..tree.len()).unwrap();
    assert_eq!(tree.chunks().count(), 0);
    assert_eq!((tree.len(), tree.line_count()), (0, 1));
    tree.check_invariants();
}

#[test]
fn delete_across_leaves_takes_several_rounds() {
    let (mut text, mut tree) = one_piece_per_char(70);
    text.insert_str(10, "\n\n");
    tree.insert(10, "\n\n").unwrap();
    // 5..50 spans many leaves and the newlines; then smaller ranges.
    for range in [5..50, 0..3, 10..20, 0..1] {
        tree.delete(range.clone()).unwrap();
        text.replace_range(range, "");
        assert_eq!(tree.to_string(), text);
        assert_eq!(tree.len(), text.len());
        assert_eq!(tree.line_count(), text.matches('\n').count() + 1);
        tree.check_invariants();
    }
}

#[test]
fn an_underfull_leaf_borrows_from_its_neighbour() {
    let text = "Hello world\nfoo\nbar\nbaz";
    let mut tree = tree_with_cuts(text, &[2, 6, 11, 12, 14, 16, 19]);
    // [He llo  world \n] [fo o\n bar \nbaz]
    tree.delete(0..11).unwrap(); // the left leaf keeps only [\n]
                                 // 1 + 4 pieces don't fit in one leaf: split evenly, 3 + 2.
    assert_eq!(root_child_sizes(&tree), [3, 2]);
    assert_eq!(
        tree.chunks().collect::<Vec<_>>(),
        ["\n", "fo", "o\n", "bar", "\nbaz"]
    );
    tree.check_invariants();
}

#[test]
fn an_underfull_leaf_merges_and_the_root_shrinks() {
    let mut tree = tree_with_cuts("abcde", &[1, 2, 3, 4]); // [a b] [c d e]
    assert_eq!(depth(&tree.root), 2);
    tree.delete(0..2).unwrap(); // [] + [c d e] fit in one leaf
    assert_eq!(depth(&tree.root), 1, "a root with one child is removed");
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["c", "d", "e"]);
    tree.check_invariants();
}

#[test]
fn the_last_child_rebalances_with_the_one_before_it() {
    let mut tree = tree_with_cuts("abcde", &[1, 2, 3, 4]); // [a b] [c d e]
    tree.delete(2..4).unwrap(); // the right leaf keeps only [e]
    assert_eq!(depth(&tree.root), 1); // [a b] + [e] fit in one leaf
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["a", "b", "e"]);
    tree.check_invariants();
}

#[test]
fn deleting_everything_from_a_deep_tree_leaves_an_empty_leaf() {
    let (_, mut tree) = one_piece_per_char(70);
    assert_eq!(depth(&tree.root), 4);
    tree.delete(0..70).unwrap();
    assert_eq!(depth(&tree.root), 1);
    assert_eq!(tree.len(), 0);
    tree.check_invariants();
    // And it still works.
    tree.insert(0, "again").unwrap();
    assert_eq!(tree.to_string(), "again");
    tree.check_invariants();
}

#[test]
fn deleting_char_by_char_keeps_the_tree_valid() {
    // Many small rounds, from the front, the back and the middle: every
    // kind of neighbour, borrow and merge, at every level.
    let (mut text, mut tree) = one_piece_per_char(70);
    let mut i = 0;
    while !text.is_empty() {
        let at = match i % 3 {
            0 => 0,
            1 => text.len() - 1,
            _ => text.len() / 2,
        };
        tree.delete(at..at + 1).unwrap();
        text.remove(at);
        assert_eq!(tree.to_string(), text);
        tree.check_invariants();
        i += 1;
    }
}

#[test]
fn a_cut_inside_a_piece_can_split_the_root_leaf() {
    let mut tree = tree_with_cuts("abcdefgh", &[1, 2, 3]); // [a] [b] [c] [defgh]
    tree.delete(4..6).unwrap(); // [a] [b] [c] [d] [gh]: 5 pieces
    assert_eq!(depth(&tree.root), 2);
    assert_eq!(
        tree.chunks().collect::<Vec<_>>(),
        ["a", "b", "c", "d", "gh"]
    );
    tree.check_invariants(); // no node got too small, so this holds
}

#[test]
fn a_cut_inside_a_piece_can_split_a_leaf_into_its_parent() {
    let text = "Hello world\nfoo\nbar\nbaz";
    let mut tree = tree_with_cuts(text, &[2, 6, 11, 12, 14, 16, 19]); // [4] [4]
    tree.delete(21..22).unwrap(); // "\nbaz" → "\nb" "z": the right leaf has 5
    let Node::Internal(children) = &*tree.root else {
        panic!("expected a root")
    };
    assert_eq!(children.len(), 3);
    assert_eq!(tree.to_string(), "Hello world\nfoo\nbar\nbz");
    tree.check_invariants();
}

#[test]
fn deleting_nothing_changes_nothing() {
    let mut tree = PieceTree::from_str("abc");
    tree.delete(1..1).unwrap();
    assert_eq!(tree.chunks().count(), 1);
}

#[test]
fn delete_rejects_bad_ranges() {
    let mut tree = PieceTree::from_str("héllo");
    #[allow(clippy::reversed_empty_ranges)]
    let reversed = 3..1;
    assert_eq!(
        tree.delete(reversed),
        Err(PositionError::ReversedRange { start: 3, end: 1 })
    );
    assert_eq!(tree.delete(0..2), Err(PositionError::NotCharBoundary(2)));
    assert_eq!(
        tree.delete(0..9),
        Err(PositionError::OutOfBounds { offset: 9, len: 6 })
    );
    assert_eq!(tree.to_string(), "héllo");
}

#[test]
fn apply_multi_cursor_insert() {
    let mut tree = PieceTree::from_str("hello world");
    let patch = Patch::from_edits(
        "hello world",
        [Edit::new(5..5, "!"), Edit::new(11..11, "!")],
    )
    .unwrap();
    tree.apply(&patch).unwrap();
    assert_eq!(chunks(&tree), ["hello", "!", " world", "!"]);
}

#[test]
fn apply_replace_and_delete() {
    let doc = "foo bar baz";
    let mut tree = PieceTree::from_str(doc);
    let patch = Patch::from_edits(doc, [Edit::new(4..7, "qux"), Edit::new(8..11, "")]).unwrap();
    tree.apply(&patch).unwrap();
    assert_eq!(tree.to_string(), "foo qux ");
}

#[test]
fn apply_length_mismatch_changes_nothing() {
    let mut tree = PieceTree::from_str("abc");
    let patch = Patch::from_edits("ab", [Edit::new(0..0, "x")]).unwrap();
    assert_eq!(
        tree.apply(&patch),
        Err(ApplyError::LengthMismatch {
            expected: 2,
            actual: 3
        })
    );
    assert_eq!(chunks(&tree), ["abc"]);
}

#[test]
fn apply_bad_boundary_changes_nothing() {
    // Made for "ab!" (3 bytes), applied to "é!" (also 3 bytes): the
    // insert at 0 would be fine, but the delete ends inside é.
    let mut tree = PieceTree::from_str("é!");
    let patch = Patch::from_edits("ab!", [Edit::new(0..0, "x"), Edit::new(0..1, "")]).unwrap();
    assert_eq!(tree.apply(&patch), Err(ApplyError::NotCharBoundary(1)));
    assert_eq!(chunks(&tree), ["é!"]);
}

/// Simulate `cursors` cursors typing "a" `keystrokes` times, the way
/// an editor would: one `Patch` per keystroke, then move every
/// cursor past its own "a" with `map_pos`.
///
/// The document is "line\n" per cursor, each cursor before a `\n`.
fn type_with_cursors(cursors: usize, keystrokes: usize) -> PieceTree {
    let mut tree = PieceTree::from_str(&"line\n".repeat(cursors));
    let mut positions: Vec<usize> = (0..cursors).map(|i| i * 5 + 4).collect();

    for _ in 0..keystrokes {
        keystroke(&mut tree, &mut positions);
    }

    let typed = "a".repeat(keystrokes);
    assert_eq!(tree.to_string(), format!("line{typed}\n").repeat(cursors));
    tree.check_invariants();
    tree
}

/// One keystroke: type "a" at every cursor, then move the cursors.
fn keystroke(tree: &mut PieceTree, positions: &mut [usize]) {
    let edits = positions.iter().map(|&p| Edit::new(p..p, "a"));
    // Built from the document itself (`TextSource`): no rendering per
    // keystroke, just two char-boundary lookups per cursor.
    let patch = Patch::from_edits(&*tree, edits).unwrap();
    tree.apply(&patch).unwrap();
    for p in positions.iter_mut() {
        *p = patch.map_pos(*p, Assoc::After).unwrap();
    }
}

#[test]
fn one_cursor_typing_stays_compact() {
    // [line] [aaaa…] [\n]: the typing optimization extends one piece.
    for keystrokes in [1, 10, 100] {
        assert_eq!(type_with_cursors(1, keystrokes).pieces().count(), 3);
    }
}

#[test]
fn multi_cursor_typing_stays_compact() {
    // The first keystroke splits the original piece around every
    // cursor: 2N + 1 pieces. With lanes, every later keystroke
    // extends each cursor's piece in its own buffer:
    //
    //   lane 0: a₁ b₁ c₁ …    lane 1: a₂ b₂ c₂ …    lane 2: a₃ b₃ c₃ …
    //
    // (With one shared add buffer it was N·(K + 1) + 1.)
    let n = 3;
    for k in [1, 4, 50] {
        let tree = type_with_cursors(n, k);
        assert_eq!(tree.pieces().count(), 2 * n + 1, "{k} keystrokes");
        assert_eq!(tree.buffers.len(), 1 + n); // original + one per lane
    }
}

#[test]
fn removing_a_cursor_costs_one_keystroke_of_pieces() {
    let mut tree = PieceTree::from_str(&"line\n".repeat(3));
    let mut positions = vec![4, 9, 14];
    keystroke(&mut tree, &mut positions);
    keystroke(&mut tree, &mut positions);
    assert_eq!(tree.pieces().count(), 7);

    // Drop the first cursor: the others shift down one lane, into
    // buffers whose tails belong to someone else, so each of them
    // gets a new piece once...
    positions.remove(0);
    keystroke(&mut tree, &mut positions);
    assert_eq!(tree.pieces().count(), 9);

    // ...and from then on they extend those new pieces again.
    keystroke(&mut tree, &mut positions);
    keystroke(&mut tree, &mut positions);
    assert_eq!(tree.pieces().count(), 9);
    assert_eq!(tree.to_string(), "lineaa\nlineaaaaa\nlineaaaaa\n");
}

#[test]
fn many_cursors_typing_in_a_deep_tree() {
    // Enough cursors that the 2N + 1 pieces fill a deep tree, so every
    // keystroke extends pieces in many different leaves.
    let n = 20;
    let tree = type_with_cursors(n, 30);
    assert!(depth(&tree.root) >= 3);
    assert_eq!(tree.pieces().count(), 2 * n + 1);
    assert_eq!(tree.buffers.len(), 1 + n);
}
