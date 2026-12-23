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

/// A tree over `text`: the original buffer cut into pieces at `cuts`
/// (ascending char boundaries), `MAX_ENTRIES` pieces per leaf, then
/// `MAX_ENTRIES` nodes per parent, level by level, until one root is
/// left. Builds by hand what inserts will build later, so reading can
/// be tested before editing exists. (The last node of a level may be
/// below `MIN_ENTRIES`; reading doesn't care.)
fn tree_with_cuts(text: &str, cuts: &[usize]) -> PieceTree {
    let mut tree = PieceTree::from_str(text);
    let mut bounds = vec![0];
    bounds.extend_from_slice(cuts);
    bounds.push(text.len());
    let pieces: Vec<Piece> = bounds
        .windows(2)
        .map(|w| Piece {
            buffer: BufferId::new(0),
            start: w[0],
            len: w[1] - w[0],
        })
        .collect();
    let mut level: Vec<Child> = pieces
        .chunks(MAX_ENTRIES)
        .map(|leaf| Child {
            metrics: leaf.iter().map(|p| tree.piece_metrics(p)).sum(),
            node: Arc::new(Node::Leaf(leaf.to_vec())),
        })
        .collect();
    while level.len() > 1 {
        level = level
            .chunks(MAX_ENTRIES)
            .map(|children| Child {
                metrics: children.iter().map(|c| c.metrics).sum(),
                node: Arc::new(Node::Internal(children.to_vec())),
            })
            .collect();
    }
    tree.root = level.pop().expect("at least one leaf").node;
    tree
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
    let text: String = (0..len).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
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
    assert_eq!(chunks, ["He", "llo ", "world", "\n", "fo", "o\n", "bar", "\nbaz"]);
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

/// Panics unless every stored metrics equals the metrics recomputed
/// from the pieces below it. Returns the node's metrics.
fn check_metrics(tree: &PieceTree, node: &Node) -> Metrics {
    match node {
        Node::Leaf(pieces) => pieces.iter().map(|p| tree.piece_metrics(p)).sum(),
        Node::Internal(children) => children
            .iter()
            .map(|child| {
                let actual = check_metrics(tree, &child.node);
                assert_eq!(child.metrics, actual, "stale child metrics");
                actual
            })
            .sum(),
    }
}

/// `check_metrics` from the root, including the tree's own metrics.
fn check_tree_metrics(tree: &PieceTree) {
    assert_eq!(tree.metrics, check_metrics(tree, &tree.root), "stale root metrics");
}

#[test]
fn insert_into_an_empty_tree() {
    let mut tree = PieceTree::new();
    tree.insert(0, "hi\n").unwrap();
    assert_eq!(tree.to_string(), "hi\n");
    assert_eq!(tree.line_count(), 2);
    check_tree_metrics(&tree);
}

#[test]
fn insert_at_start_middle_and_end() {
    let mut tree = PieceTree::from_str("hello world");
    tree.insert(5, ",").unwrap();
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["hello", ",", " world"]);
    tree.insert(0, "> ").unwrap();
    assert_eq!(tree.chunks().collect::<Vec<_>>(), ["> ", "hello", ",", " world"]);
    tree.insert(tree.len(), "!").unwrap();
    assert_eq!(tree.to_string(), "> hello, world!");
    check_tree_metrics(&tree);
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
        check_tree_metrics(&tree);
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
fn inserting_nothing_changes_nothing() {
    let mut tree = PieceTree::from_str("abc");
    tree.insert(1, "").unwrap();
    assert_eq!(tree.chunks().count(), 1);
    assert_eq!(tree.lanes.len(), 0, "no add buffer created");
}
