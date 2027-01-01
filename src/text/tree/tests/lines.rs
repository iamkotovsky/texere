//! Lines and points.

use std::borrow::Cow;

use super::*;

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

#[test]
fn a_line_is_its_text_without_the_line_break() {
    let tree = PieceTree::from_str("ab\r\ncd\n\nlast\r");
    assert_eq!(tree.line(0).as_deref(), Some("ab")); // `\r\n`: both go
    assert_eq!(tree.line(1).as_deref(), Some("cd"));
    assert_eq!(tree.line(2).as_deref(), Some(""));
    // No `\n` after it, so this `\r` breaks no line: it is text.
    assert_eq!(tree.line(3).as_deref(), Some("last\r"));
    assert_eq!(tree.line(4), None);
    assert_eq!(PieceTree::new().line(0).as_deref(), Some("")); // one empty line
}

#[test]
fn a_line_in_one_piece_is_borrowed() {
    let mut tree = PieceTree::from_str("one\r\ntwo\nthree");
    assert!(matches!(tree.line(0), Some(Cow::Borrowed("one"))));
    assert!(matches!(tree.line(2), Some(Cow::Borrowed("three"))));
    // An insert in the middle splits the line over three pieces.
    tree.insert(5, "-").unwrap();
    assert!(matches!(tree.line(1), Some(Cow::Owned(line)) if line == "-two"));
    // A `\r\n` split across pieces: the `\r` is still dropped.
    tree.insert(3, "!\r").unwrap();
    tree.delete(5..6).unwrap();
    assert_eq!(tree.to_string(), "one!\r\n-two\nthree");
    assert_eq!(tree.line(0).as_deref(), Some("one!"));
}
