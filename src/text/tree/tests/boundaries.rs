//! Char boundaries and clip.

use super::*;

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
    // Past the end is the end, even when the end is 0: `None` only at 0.
    assert_eq!(PieceTree::new().prev_char_boundary(5), Some(0));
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
