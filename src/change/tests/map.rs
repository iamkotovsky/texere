//! `map_pos` and `map_positions`.

use super::*;

#[test]
fn map_pos_two_cursors_typing() {
    // "hello world" with cursors at 5 and 11, type "!" at both.
    let patch = Patch::from_edits("hello world", [Edit::new(5..5, "!"), Edit::new(11..11, "!")])
        .unwrap();
    // The typing cursors move past their "!".
    assert_eq!(patch.map_pos(5, After), Some(6));
    assert_eq!(patch.map_pos(11, After), Some(13));
    // Before: stay in front of the own "!", but still shift by the first one.
    assert_eq!(patch.map_pos(5, Before), Some(5));
    assert_eq!(patch.map_pos(11, Before), Some(12));
}

#[test]
fn map_pos_around_a_replacement() {
    // "foo bar baz" → "foo qux baz"
    let patch = Patch::from_edits("foo bar baz", [Edit::new(4..7, "qux")]).unwrap();
    assert_eq!(patch.map_pos(2, After), Some(2)); // before: unchanged
    assert_eq!(patch.map_pos(4, Before), Some(4)); // at start: front of "qux"
    assert_eq!(patch.map_pos(4, After), Some(7)); // at start: end of "qux"
    assert_eq!(patch.map_pos(5, Before), Some(7)); // inside deleted: end of "qux"
    assert_eq!(patch.map_pos(7, Before), Some(7)); // right after deleted text
    assert_eq!(patch.map_pos(9, After), Some(9)); // after: shifted by 3 - 3 = 0
}

#[test]
fn map_pos_around_a_delete() {
    // "abcdef" → "aef"
    let patch = Patch::from_edits("abcdef", [Edit::new(1..4, "")]).unwrap();
    assert_eq!(patch.map_pos(1, After), Some(1));
    assert_eq!(patch.map_pos(2, After), Some(1)); // inside: collapses
    assert_eq!(patch.map_pos(4, After), Some(1));
    assert_eq!(patch.map_pos(5, After), Some(2)); // after: shifted by -3
    assert_eq!(patch.map_pos(6, After), Some(3)); // end of document
}

#[test]
fn map_pos_out_of_bounds() {
    let patch = Patch::from_edits("abc", []).unwrap();
    assert_eq!(patch.map_pos(3, After), Some(3));
    assert_eq!(patch.map_pos(4, After), None);
}

#[test]
fn map_positions_three_cursors_typing() {
    // The example from the docs, with a third cursor.
    let edits = [2, 5, 8].map(|p| Edit::new(p..p, "x"));
    let patch = Patch::from_edits("aaaaaaaaaa", edits).unwrap();
    assert_eq!(mapped(&patch, &[2, 5, 8], After), Some(vec![3, 7, 11]));
    // Before: in front of the own "x", shifted by the earlier ones.
    assert_eq!(mapped(&patch, &[2, 5, 8], Before), Some(vec![2, 6, 10]));
}

#[test]
fn map_positions_around_a_replacement() {
    // "foo bar baz" → "foo qux baz", the cases of map_pos_around_a_replacement.
    let patch = Patch::from_edits("foo bar baz", [Edit::new(4..7, "qux")]).unwrap();
    assert_eq!(mapped(&patch, &[2, 4, 5, 7, 9], Before), Some(vec![2, 4, 7, 7, 9]));
    assert_eq!(mapped(&patch, &[2, 4, 5, 7, 9], After), Some(vec![2, 7, 7, 7, 9]));
}

#[test]
fn map_positions_with_duplicates() {
    // Two cursors at the same place move together.
    let patch = Patch::from_edits("abc", [Edit::new(1..1, "X")]).unwrap();
    assert_eq!(mapped(&patch, &[1, 1, 3, 3], After), Some(vec![2, 2, 4, 4]));
    assert_eq!(mapped(&patch, &[1, 1], Before), Some(vec![1, 1]));
}

#[test]
fn map_positions_empty_and_identity() {
    let patch = Patch::from_edits("abc", []).unwrap();
    assert_eq!(mapped(&patch, &[], After), Some(vec![]));
    assert_eq!(mapped(&patch, &[0, 1, 2, 3], After), Some(vec![0, 1, 2, 3]));
}

#[test]
fn map_positions_out_of_bounds_changes_nothing() {
    let patch = Patch::from_edits("abc", [Edit::new(0..0, "X")]).unwrap();
    let mut positions = vec![0, 2, 4];
    assert_eq!(patch.map_positions(&mut positions, After), None);
    // Not half-mapped: the valid positions before 4 are untouched too.
    assert_eq!(positions, [0, 2, 4]);
}
