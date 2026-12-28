use super::*;
use crate::testing::char_boundaries;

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
fn fresh_trees_pass_the_checker() {
    PieceTree::new().check_invariants();
    PieceTree::from_str("héllo\nwörld").check_invariants();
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

/// The number of entries in each of the root's children.
fn root_child_sizes(tree: &PieceTree) -> Vec<usize> {
    match &*tree.root {
        Node::Internal(children) => children.iter().map(|c| c.node.entry_count()).collect(),
        Node::Leaf(_) => panic!("expected an internal root"),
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

// ---- lines and points (the same expectations as the table's) ----

#[test]
fn offset_to_point_in_one_piece() {
    let tree = PieceTree::from_str("ab\ncd\n");
    let point = |offset| tree.offset_to_point(offset).unwrap();
    assert_eq!(point(0), Point::new(0, 0));
    assert_eq!(point(2), Point::new(0, 2)); // the \n belongs to line 0
    assert_eq!(point(3), Point::new(1, 0));
    assert_eq!(point(5), Point::new(1, 2));
    assert_eq!(point(6), Point::new(2, 0)); // empty last line
}

#[test]
fn offset_to_point_across_pieces() {
    let mut tree = PieceTree::from_str("one\ntwo");
    tree.insert(3, "\nmid").unwrap(); // [one][\nmid][\ntwo]
    assert_eq!(tree.to_string(), "one\nmid\ntwo");
    let point = |offset| tree.offset_to_point(offset).unwrap();
    assert_eq!(point(5), Point::new(1, 1)); // newline from the add buffer
    assert_eq!(point(9), Point::new(2, 1)); // newline from the original
    assert_eq!(point(11), Point::new(2, 3));
}

#[test]
fn columns_are_bytes() {
    let tree = PieceTree::from_str("é\r\nx");
    assert_eq!(tree.offset_to_point(2), Ok(Point::new(0, 2))); // after é
    assert_eq!(tree.offset_to_point(3), Ok(Point::new(0, 3))); // after \r
    assert_eq!(tree.offset_to_point(4), Ok(Point::new(1, 0)));
    assert_eq!(tree.point_to_offset(Point::new(0, 2)), Ok(2));
}

#[test]
fn point_to_offset_valid_columns() {
    let tree = PieceTree::from_str("ab\ncd");
    assert_eq!(tree.point_to_offset(Point::new(0, 0)), Ok(0));
    assert_eq!(tree.point_to_offset(Point::new(0, 2)), Ok(2)); // at the \n
    assert_eq!(tree.point_to_offset(Point::new(1, 0)), Ok(3));
    assert_eq!(tree.point_to_offset(Point::new(1, 2)), Ok(5)); // document end
}

#[test]
fn point_to_offset_errors() {
    let tree = PieceTree::from_str("ab\né");
    assert_eq!(
        tree.point_to_offset(Point::new(2, 0)),
        Err(PositionError::LineOutOfBounds {
            line: 2,
            line_count: 2
        })
    );
    // One past the \n would be on the next line.
    assert_eq!(
        tree.point_to_offset(Point::new(0, 3)),
        Err(PositionError::ColumnOutOfBounds {
            line: 0,
            byte_col: 3
        })
    );
    // Past the end of the document on the last line.
    assert_eq!(
        tree.point_to_offset(Point::new(1, 3)),
        Err(PositionError::ColumnOutOfBounds {
            line: 1,
            byte_col: 3
        })
    );
    // Inside é.
    assert_eq!(
        tree.point_to_offset(Point::new(1, 1)),
        Err(PositionError::NotCharBoundary(4))
    );
    // No overflow panic for absurd columns.
    assert_eq!(
        tree.point_to_offset(Point::new(1, usize::MAX)),
        Err(PositionError::ColumnOutOfBounds {
            line: 1,
            byte_col: usize::MAX
        })
    );
}

#[test]
fn offset_to_point_errors() {
    let tree = PieceTree::from_str("é");
    assert_eq!(
        tree.offset_to_point(3),
        Err(PositionError::OutOfBounds { offset: 3, len: 2 })
    );
    assert_eq!(
        tree.offset_to_point(1),
        Err(PositionError::NotCharBoundary(1))
    );
}

#[test]
fn points_in_a_deep_tree() {
    // Newlines in several leaves and levels, some leaves without any.
    let text = "ab\ncd\n\nefghij\nk\nlmnopqrstu\nvwxyz\n";
    let cuts: Vec<usize> = (1..text.len()).collect(); // one piece per byte
    let tree = tree_with_cuts(text, &cuts);
    assert!(depth(&tree.root) >= 3);
    for offset in 0..=text.len() {
        let before = &text[..offset];
        let expected = Point::new(
            before.matches('\n').count(),
            offset - before.rfind('\n').map_or(0, |i| i + 1),
        );
        assert_eq!(
            tree.offset_to_point(offset),
            Ok(expected),
            "offset {offset}"
        );
        assert_eq!(
            tree.point_to_offset(expected),
            Ok(offset),
            "offset {offset}"
        );
    }
    assert_eq!(tree.line_start(7), Some(text.len())); // 7 newlines: the empty line 7
    assert_eq!(tree.line_start(8), None);
}

#[test]
fn line_of_and_line_range_in_a_deep_tree() {
    let text = "ab\ncd\n\nefghij\nk\nlmnopqrstu\nvwxyz\n";
    let cuts: Vec<usize> = (1..text.len()).collect(); // one piece per byte
    let tree = tree_with_cuts(text, &cuts);
    let mut start = 0;
    for (line, content) in text.split('\n').enumerate() {
        let range = start..start + content.len();
        assert_eq!(tree.line_range(line), Some(range.clone()), "line {line}");
        for offset in range.start..=range.end {
            assert_eq!(tree.line_of(offset), Some(line), "offset {offset}");
        }
        start = range.end + 1;
    }
    assert_eq!(tree.line_range(8), None);
    assert_eq!(tree.line_of(text.len() + 1), None);
}

#[test]
fn line_of_works_inside_a_char() {
    let tree = PieceTree::from_str("é\nü");
    assert_eq!(tree.line_of(1), Some(0)); // inside é
    assert_eq!(tree.line_of(4), Some(1)); // inside ü
}

// ---- char boundaries and clip (the same expectations as the table's) ----

#[test]
fn next_char_boundary_steps_over_whole_chars() {
    let tree = PieceTree::from_str("aé🦀"); // boundaries 0, 1, 3, 7
    let next = |offset| tree.next_char_boundary(offset);
    assert_eq!(next(0), Some(1));
    assert_eq!(next(1), Some(3));
    assert_eq!(next(3), Some(7));
    assert_eq!(next(7), None); // document end
    assert_eq!(next(2), Some(3)); // from inside é
    assert_eq!(next(5), Some(7)); // from inside 🦀
    assert_eq!(next(100), None);
}

#[test]
fn prev_char_boundary_steps_over_whole_chars() {
    let tree = PieceTree::from_str("aé🦀");
    let prev = |offset| tree.prev_char_boundary(offset);
    assert_eq!(prev(7), Some(3));
    assert_eq!(prev(3), Some(1));
    assert_eq!(prev(1), Some(0));
    assert_eq!(prev(0), None); // document start
    assert_eq!(prev(2), Some(1)); // from inside é
    assert_eq!(prev(5), Some(3)); // from inside 🦀
    assert_eq!(prev(100), Some(7));
}

#[test]
fn char_boundaries_across_pieces() {
    let mut tree = PieceTree::from_str("é🦀");
    tree.insert(2, "x").unwrap(); // [é][x][🦀]
    assert_eq!(tree.next_char_boundary(2), Some(3)); // over x
    assert_eq!(tree.next_char_boundary(3), Some(7)); // over 🦀
    assert_eq!(tree.prev_char_boundary(3), Some(2)); // back over x
    assert_eq!(tree.prev_char_boundary(2), Some(0)); // back into the previous piece
}

#[test]
fn is_char_boundary_checks_any_offset() {
    let mut tree = PieceTree::from_str("é🦀"); // é 0..2, 🦀 2..6
    tree.insert(2, "x").unwrap(); // [é][x][🦀]: é 0..2, x 2..3, 🦀 3..7
    let valid: Vec<usize> = (0..=9).filter(|&o| tree.is_char_boundary(o)).collect();
    assert_eq!(valid, [0, 2, 3, 7]);
}

#[test]
fn clip_snaps_inside_a_char() {
    let tree = PieceTree::from_str("aé🦀"); // boundaries 0, 1, 3, 7
    assert_eq!(tree.clip(2, Bias::Left), 1);
    assert_eq!(tree.clip(2, Bias::Right), 3);
    assert_eq!(tree.clip(5, Bias::Left), 3);
    assert_eq!(tree.clip(5, Bias::Right), 7);
}

#[test]
fn clip_keeps_valid_offsets() {
    let tree = PieceTree::from_str("aé🦀");
    for offset in [0, 1, 3, 7] {
        assert_eq!(tree.clip(offset, Bias::Left), offset);
        assert_eq!(tree.clip(offset, Bias::Right), offset);
    }
}

#[test]
fn clip_past_the_end() {
    let tree = PieceTree::from_str("ab");
    assert_eq!(tree.clip(99, Bias::Left), 2);
    assert_eq!(PieceTree::new().clip(5, Bias::Right), 0);
}

#[test]
fn clip_point_past_line_end() {
    let tree = PieceTree::from_str("ab\ncd\né"); // é is line 2, bytes 6..8
    let clip = |line, col| tree.clip_point(Point::new(line, col), Bias::Left);
    assert_eq!(clip(0, 1), Point::new(0, 1)); // valid: unchanged
    assert_eq!(clip(0, 9), Point::new(0, 2)); // before the \n
    assert_eq!(clip(1, 99), Point::new(1, 2));
    assert_eq!(clip(2, 5), Point::new(2, 2)); // last line: document end
    assert_eq!(clip(2, usize::MAX), Point::new(2, 2)); // no overflow
}

#[test]
fn clip_point_inside_a_char() {
    let tree = PieceTree::from_str("ab\né");
    assert_eq!(
        tree.clip_point(Point::new(1, 1), Bias::Left),
        Point::new(1, 0)
    );
    assert_eq!(
        tree.clip_point(Point::new(1, 1), Bias::Right),
        Point::new(1, 2)
    );
}

#[test]
fn clip_point_below_last_line() {
    let tree = PieceTree::from_str("ab\ncd");
    assert_eq!(
        tree.clip_point(Point::new(7, 0), Bias::Left),
        Point::new(1, 2)
    );

    let tree = PieceTree::from_str("a\n"); // line 1 exists, empty
    assert_eq!(
        tree.clip_point(Point::new(1, 5), Bias::Left),
        Point::new(1, 0)
    );
    assert_eq!(
        tree.clip_point(Point::new(2, 0), Bias::Left),
        Point::new(1, 0)
    );

    let empty = PieceTree::new();
    assert_eq!(
        empty.clip_point(Point::new(3, 3), Bias::Right),
        Point::new(0, 0)
    );
}

#[test]
fn char_boundaries_across_leaves() {
    // One piece per char: every char boundary is a piece boundary, and
    // many are leaf boundaries, where `prev` has to look into the
    // previous leaf.
    let text = "aé🦀bü€c𝄞dé🦀e";
    let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    let tree = tree_with_cuts(text, &cuts);
    assert!(depth(&tree.root) >= 2);
    let boundaries = char_boundaries(text);
    let forward: Vec<usize> =
        std::iter::successors(Some(0), |&o| tree.next_char_boundary(o)).collect();
    assert_eq!(forward, boundaries);
    let mut backward: Vec<usize> =
        std::iter::successors(Some(tree.len()), |&o| tree.prev_char_boundary(o)).collect();
    backward.reverse();
    assert_eq!(backward, boundaries);
}

// ---- slicing (the same expectations as the table's) ----

/// "> hello, world!" as [> ][hello][,][ world][!]
fn five_pieces() -> PieceTree {
    let mut tree = PieceTree::from_str("hello world");
    tree.insert(5, ",").unwrap();
    tree.insert(0, "> ").unwrap();
    tree.insert(tree.len(), "!").unwrap();
    assert_eq!(chunks(&tree), ["> ", "hello", ",", " world", "!"]);
    tree
}

fn chunks(tree: &PieceTree) -> Vec<&str> {
    tree.chunks().collect()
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

// ---- apply and lanes (the same expectations as the table's) ----

use crate::change::Edit;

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

// ---- multi-cursor fragmentation ----

use crate::change::Assoc;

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
fn walk_at<'a>(tree: &'a PieceTree, walk: &scanner::Walk<'a>) -> Option<(usize, &'a str)> {
    walk.piece().map(|piece| (walk.start(), tree.piece_text(piece)))
}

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

mod props {
    use super::*;
    use crate::testing::{char_boundaries, make_edits, text};


    #[derive(Debug, Clone, Copy)]
    enum Read {
        Next,
        Prev,
        Peek,
        PeekBack,
    }

    fn read() -> impl Strategy<Value = Read> {
        prop_oneof![Just(Read::Next), Just(Read::Prev), Just(Read::Peek), Just(Read::PeekBack)]
    }

    /// Follow `reads` from `start` (an `Index` into the char boundaries)
    /// and check every one against `text` itself.
    fn check_scanner(tree: &PieceTree, text: &str, start: Index, reads: &[Read]) -> Result<(), TestCaseError> {
        let boundaries = char_boundaries(text);
        let mut offset = boundaries[start.index(boundaries.len())];
        let mut scanner = tree.scanner(offset).unwrap();
        for &read in reads {
            let ahead = text[offset..].chars().next();
            let behind = text[..offset].chars().next_back();
            let got = match read {
                Read::Next => scanner.next(),
                Read::Prev => scanner.prev(),
                Read::Peek => scanner.peek(),
                Read::PeekBack => scanner.peek_back(),
            };
            let (want, moved) = match read {
                Read::Next => (ahead, ahead.map_or(0, |c| c.len_utf8() as isize)),
                Read::Prev => (behind, behind.map_or(0, |c| -(c.len_utf8() as isize))),
                Read::Peek => (ahead, 0),
                Read::PeekBack => (behind, 0),
            };
            prop_assert_eq!(got, want, "{:?} at {}", read, offset);
            offset = offset.checked_add_signed(moved).unwrap();
            prop_assert_eq!(scanner.offset(), offset);
        }
        Ok(())
    }

    proptest! {
        /// Random reads both ways agree with the `String`: in edited
        /// trees ...
        #[test]
        fn a_scanner_agrees_with_the_string(
            (tree, model) in edited_tree(),
            start in any::<Index>(),
            reads in prop::collection::vec(read(), 0..80),
        ) {
            check_scanner(&tree, &model, start, &reads)?;
        }

        /// ... and in deep ones, multi-byte chars cut one per piece.
        #[test]
        fn a_scanner_agrees_with_the_string_in_a_deep_tree(
            text in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n')], 1..60)
                .prop_map(String::from_iter),
            start in any::<Index>(),
            reads in prop::collection::vec(read(), 0..200),
        ) {
            let cuts: Vec<usize> = char_boundaries(&text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
            let tree = tree_with_cuts(&text, &cuts);
            check_scanner(&tree, &text, start, &reads)?;
        }
    }

    /// Follow `moves` (true: next piece, false: previous) from `offset`,
    /// checking every step against the list of pieces.
    fn check_walk(tree: &PieceTree, offset: usize, moves: &[bool]) -> Result<(), TestCaseError> {
        let pieces = starts_and_pieces(tree);
        let (mut walk, inner) = tree.walk(offset);
        if pieces.is_empty() {
            prop_assert_eq!(walk.piece(), None);
            return Ok(());
        }
        // The piece starting at or before `offset`: at a boundary the one
        // starting there, at the end the last.
        let mut at = pieces.iter().rposition(|&(start, _)| start <= offset).unwrap();
        prop_assert_eq!(inner, offset - pieces[at].0);
        prop_assert_eq!(walk_at(tree, &walk), Some(pieces[at]));
        for &forward in moves {
            let moved = if forward { walk.next_piece() } else { walk.prev_piece() };
            let can = if forward { at + 1 < pieces.len() } else { at > 0 };
            prop_assert_eq!(moved.is_some(), can);
            if can {
                at = if forward { at + 1 } else { at - 1 };
            }
            prop_assert_eq!(walk_at(tree, &walk), Some(pieces[at]));
        }
        Ok(())
    }

    proptest! {
        /// Random steps both ways visit the tree's pieces in order, with
        /// their offsets, and stay put at either end: in edited trees ...
        #[test]
        fn a_walk_agrees_with_the_pieces(
            (tree, model) in edited_tree(),
            at in any::<prop::sample::Index>(),
            moves in prop::collection::vec(any::<bool>(), 0..60),
        ) {
            check_walk(&tree, at.index(model.len() + 1), &moves)?;
        }

        /// ... and in deep ones, one piece per char.
        #[test]
        fn a_walk_agrees_with_the_pieces_of_a_deep_tree(
            len in 1..120usize,
            at in any::<prop::sample::Index>(),
            moves in prop::collection::vec(any::<bool>(), 0..200),
        ) {
            let (_, tree) = one_piece_per_char(len);
            check_walk(&tree, at.index(len + 1), &moves)?;
        }
    }
    // `raw_edits` here makes this module's RawEdits; these seed a `Patch`.
    use crate::testing::raw_edits as raw_patch_edits;
    use crate::text::PieceTable;
    use proptest::prelude::*;
    use proptest::sample::Index;

    /// The seed of one edit. Positions are `Index` seeds that become char
    /// boundaries once the text is known; `None` means "at the cursor",
    /// where the previous edit ended. That makes typing runs (which
    /// extend a piece) and backspacing common instead of almost never.
    #[derive(Debug, Clone)]
    enum RawEdit {
        Insert(Option<Index>, String),
        /// Delete the range between two random positions.
        Delete(Index, Index),
        /// Delete the char before the cursor, if there is one.
        Backspace,
    }

    /// Mostly inserts, so trees still grow to depth 3–4 with
    /// `MAX_ENTRIES` 4, but with enough deletes to shrink them again.
    fn raw_edits() -> impl Strategy<Value = Vec<RawEdit>> {
        let edit = prop_oneof![
            6 => (prop::option::of(any::<Index>()), text(4))
                .prop_map(|(at, text)| RawEdit::Insert(at, text)),
            1 => (any::<Index>(), any::<Index>()).prop_map(|(a, b)| RawEdit::Delete(a, b)),
            2 => Just(RawEdit::Backspace),
        ];
        prop::collection::vec(edit, 0..100)
    }

    /// The same edit on the model, the table and the tree. Returns the
    /// new cursor.
    fn apply_edit(
        model: &mut String,
        table: &mut PieceTable,
        tree: &mut PieceTree,
        cursor: usize,
        edit: RawEdit,
    ) -> usize {
        let range = match edit {
            RawEdit::Insert(at, text) => {
                let offset = match at {
                    Some(index) => *index.get(&char_boundaries(model)),
                    None => cursor,
                };
                model.insert_str(offset, &text);
                table.insert(offset, &text).unwrap();
                tree.insert(offset, &text).unwrap();
                return offset + text.len();
            }
            RawEdit::Delete(a, b) => {
                let boundaries = char_boundaries(model);
                let (a, b) = (*a.get(&boundaries), *b.get(&boundaries));
                a.min(b)..a.max(b)
            }
            RawEdit::Backspace => match model[..cursor].chars().next_back() {
                Some(c) => cursor - c.len_utf8()..cursor,
                None => cursor..cursor,
            },
        };
        model.replace_range(range.clone(), "");
        table.delete(range.clone()).unwrap();
        tree.delete(range.clone()).unwrap();
        // The cursor stays at the same text: before the range, it doesn't
        // move; inside, it goes to the start; after, it moves left.
        if cursor <= range.start {
            cursor
        } else {
            range.start + cursor.saturating_sub(range.end)
        }
    }

    /// A tree and a table shaped by the same random edits, and the
    /// `String` both should equal.
    fn edited() -> impl Strategy<Value = (PieceTree, PieceTable, String)> {
        (text(20), raw_edits()).prop_map(|(initial, edits)| {
            let mut model = initial.clone();
            let mut table = PieceTable::from_str(&initial);
            let mut tree = PieceTree::from_str(&initial);
            let mut cursor = 0;
            for edit in edits {
                cursor = apply_edit(&mut model, &mut table, &mut tree, cursor, edit);
            }
            (tree, table, model)
        })
    }

    /// `edited` without the table.
    fn edited_tree() -> impl Strategy<Value = (PieceTree, String)> {
        edited().prop_map(|(tree, _, model)| (tree, model))
    }

    proptest! {
        /// `line_of`, `line_start` and `line_range` agree with the `String`, in a deep
        /// tree (one piece per byte) of a text with many lines.
        #[test]
        fn line_of_and_line_range_agree_with_the_string(
            text in prop::collection::vec(prop_oneof![Just('\n'), Just('a'), Just('é')], 0..40)
                .prop_map(String::from_iter)
        ) {
            let cuts: Vec<usize> = char_boundaries(&text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
            // `tree_with_cuts` needs a piece; an empty text has none.
            let tree = if text.is_empty() { PieceTree::new() } else { tree_with_cuts(&text, &cuts) };
            for offset in 0..=text.len() + 1 {
                let expected = (offset <= text.len()).then(|| text.as_bytes()[..offset].iter().filter(|&&b| b == b'\n').count());
                prop_assert_eq!(tree.line_of(offset), expected, "offset {}", offset);
            }
            let mut start = 0;
            for (line, content) in text.split('\n').enumerate() {
                prop_assert_eq!(tree.line_range(line), Some(start..start + content.len()));
                prop_assert_eq!(tree.line_start(line), Some(start));
                start += content.len() + 1;
            }
            prop_assert_eq!(tree.line_range(tree.line_count()), None);
            prop_assert_eq!(tree.line_start(tree.line_count()), None);
        }

        #[test]
        fn from_str_round_trips(text in any::<String>()) {
            let tree = PieceTree::from_str(&text);
            tree.check_invariants();
            prop_assert_eq!(tree.len(), text.len());
            prop_assert_eq!(tree.to_string(), text);
        }

        /// The tree must behave exactly like the table: same text, and
        /// the same pieces, because both cut and extend pieces by the
        /// same rules (rebalancing moves pieces between nodes, it never
        /// joins them). Checked after *every* edit, so a failure points
        /// at the edit that broke it.
        #[test]
        fn edits_match_the_table(initial in text(20), edits in raw_edits()) {
            let mut model = initial.clone();
            let mut table = PieceTable::from_str(&initial);
            let mut tree = PieceTree::from_str(&initial);
            let mut cursor = 0;
            for edit in edits {
                cursor = apply_edit(&mut model, &mut table, &mut tree, cursor, edit);

                tree.check_invariants();
                prop_assert_eq!(tree.len(), model.len());
                prop_assert_eq!(tree.line_count(), model.matches('\n').count() + 1);
                prop_assert_eq!(tree.to_string(), model.clone());
                let tree_chunks: Vec<&str> = tree.chunks().collect();
                let table_chunks: Vec<&str> = table.chunks().collect();
                prop_assert_eq!(tree_chunks, table_chunks);
            }
        }

        #[test]
        fn compact_keeps_the_document((mut tree, mut model) in edited_tree(), edits in raw_edits()) {
            tree.compact();
            tree.check_invariants();
            prop_assert_eq!(tree.to_string(), model.clone());
            prop_assert_eq!(tree.line_count(), model.matches('\n').count() + 1);
            prop_assert!(tree.chunks().count() <= 1);

            // And it edits like any tree afterwards.
            let mut table = PieceTable::from_str(&model);
            let mut cursor = 0;
            for edit in edits {
                cursor = apply_edit(&mut model, &mut table, &mut tree, cursor, edit);
                tree.check_invariants();
                prop_assert_eq!(tree.to_string(), model.clone());
            }
        }

        #[test]
        fn first_non_boundary_agrees_with_is_char_boundary(
            (tree, model) in edited_tree(),
            picks in prop::collection::vec(any::<Index>(), 0..20),
        ) {
            // All offsets: the first one inside a char, if any.
            let expected = (0..=model.len()).find(|&o| !model.is_char_boundary(o));
            prop_assert_eq!(tree.first_non_boundary(0..=model.len()), expected);
            // A sparse ascending selection: leaves get skipped in between.
            let mut offsets: Vec<usize> = picks.iter().map(|i| i.index(model.len() + 1)).collect();
            offsets.sort_unstable();
            let expected = offsets.iter().copied().find(|&o| !model.is_char_boundary(o));
            prop_assert_eq!(tree.first_non_boundary(offsets), expected);
        }

        /// Every char boundary maps to the point the `String` says, and
        /// back. Trees shaped by inserts and deletes have newlines spread
        /// over many leaves, and leaves without any.
        #[test]
        fn offset_point_round_trip((tree, model) in edited_tree()) {
            for offset in char_boundaries(&model) {
                let before = &model[..offset];
                let expected = Point::new(
                    before.matches('\n').count(),
                    offset - before.rfind('\n').map_or(0, |i| i + 1),
                );
                prop_assert_eq!(tree.offset_to_point(offset), Ok(expected));
                prop_assert_eq!(tree.point_to_offset(expected), Ok(offset));
            }
        }

        /// Walking char by char visits exactly the char boundaries,
        /// forwards and backwards.
        #[test]
        fn char_walk_visits_every_boundary((tree, model) in edited_tree()) {
            let boundaries = char_boundaries(&model);

            let forward: Vec<usize> =
                std::iter::successors(Some(0), |&o| tree.next_char_boundary(o)).collect();
            prop_assert_eq!(&forward, &boundaries);

            let mut backward: Vec<usize> =
                std::iter::successors(Some(tree.len()), |&o| tree.prev_char_boundary(o))
                    .collect();
            backward.reverse();
            prop_assert_eq!(&backward, &boundaries);
        }

        #[test]
        fn clip_snaps_to_the_nearest_boundary(
            (tree, model) in edited_tree(),
            index in any::<Index>(),
        ) {
            // Any byte offset, valid or not, up to 2 past the end.
            let offset = index.index(model.len() + 3);
            prop_assert_eq!(tree.is_char_boundary(offset), model.is_char_boundary(offset));

            let left = tree.clip(offset, Bias::Left);
            let right = tree.clip(offset, Bias::Right);
            let clamped = offset.min(model.len());
            // Valid, and the closest boundary on its side.
            prop_assert!(model.is_char_boundary(left) && model.is_char_boundary(right));
            prop_assert!(left <= clamped && clamped <= right);
            prop_assert!((left + 1..clamped).all(|i| !model.is_char_boundary(i)));
            prop_assert!((clamped + 1..right).all(|i| !model.is_char_boundary(i)));
        }

        #[test]
        fn clip_point_gives_valid_points(
            (tree, _) in edited_tree(),
            raw in any::<(Index, Index)>(),
        ) {
            // Any point, valid or not: up to 2 lines below the last one,
            // columns up to 40 bytes.
            let line_count = tree.line_count();
            let point = Point::new(raw.0.index(line_count + 2), raw.1.index(41));
            for bias in [Bias::Left, Bias::Right] {
                let clipped = tree.clip_point(point, bias);
                prop_assert!(tree.point_to_offset(clipped).is_ok(), "{clipped:?} invalid");
                if point.line < line_count {
                    prop_assert_eq!(clipped.line, point.line);
                }
                if tree.point_to_offset(point).is_ok() {
                    prop_assert_eq!(clipped, point);
                }
            }
        }

        #[test]
        fn slices_match_string((tree, model) in edited_tree(), ends in any::<(Index, Index)>()) {
            let boundaries = char_boundaries(&model);
            let (a, b) = (*ends.0.get(&boundaries), *ends.1.get(&boundaries));
            let range = a.min(b)..a.max(b);

            let chunks: Vec<&str> = tree.chunks_in(range.clone()).unwrap().collect();
            prop_assert!(chunks.iter().all(|c| !c.is_empty()), "empty chunk: {chunks:?}");
            prop_assert_eq!(chunks.concat(), &model[range]);
        }

        /// `apply` gives the text `Patch::apply` gives, and exactly the
        /// table's pieces: inserts go to the same lanes, deletes cut the
        /// same way. Several changes in a row, each made for the current
        /// text, so lanes are reused across changes.
        #[test]
        fn apply_matches_the_table(
            (mut tree, mut table, _) in edited(),
            raw_patches in prop::collection::vec(raw_patch_edits(), 1..4),
        ) {
            for raw in raw_patches {
                let doc = tree.to_string();
                let patch = Patch::from_edits(&doc, make_edits(&doc, raw)).unwrap();
                let expected = patch.apply(&doc).unwrap();

                tree.apply(&patch).unwrap();
                table.apply(&patch).unwrap();
                tree.check_invariants();
                prop_assert_eq!(tree.to_string(), expected);
                let tree_chunks: Vec<&str> = tree.chunks().collect();
                let table_chunks: Vec<&str> = table.chunks().collect();
                prop_assert_eq!(tree_chunks, table_chunks);
            }
        }

        /// Building a `Patch` from the tree (`TextSource`) gives exactly
        /// what building it from the rendered text gives: the same ops,
        /// the same inverse, and the same error for bad edits.
        #[test]
        fn patches_from_the_tree_match_patches_from_its_text(
            (tree, model) in edited_tree(),
            raw in prop::collection::vec((any::<Index>(), any::<Index>(), text(3)), 0..5),
        ) {
            // Any byte offsets up to 2 past the end, not only char
            // boundaries, so some edits are invalid. Sorted and paired up,
            // so they are ordered and don't overlap.
            let mut points: Vec<usize> = raw
                .iter()
                .flat_map(|(a, b, _)| [a.index(model.len() + 3), b.index(model.len() + 3)])
                .collect();
            points.sort();
            let edits: Vec<Edit<'static>> = points
                .chunks(2)
                .zip(&raw)
                .map(|(ends, (_, _, text))| Edit::new(ends[0]..ends[1], text.clone()))
                .collect();

            let from_tree = Patch::from_edits(&tree, edits.clone());
            let from_text = Patch::from_edits(model.as_str(), edits);
            prop_assert_eq!(&from_tree, &from_text);
            if let Ok(patch) = from_text {
                prop_assert_eq!(patch.invert(&tree), patch.invert(model.as_str()));
            }
        }

        /// `locate` finds, for every byte offset, the piece the walk over
        /// all pieces says contains it, and the right offset inside it.
        #[test]
        fn locate_agrees_with_pieces((tree, _) in edited_tree()) {
            let mut piece_start = 0;
            for piece in tree.pieces() {
                for inner in 0..piece.len {
                    let found = tree.locate(piece_start + inner).unwrap();
                    prop_assert_eq!(found, (*piece, inner));
                }
                piece_start += piece.len;
            }
            prop_assert_eq!(tree.locate(tree.len()), None);
        }
    }
}
