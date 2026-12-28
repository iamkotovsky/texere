//! Moving by chars: arrows and Shift+arrows.

use super::*;

#[test]
fn arrows_move_a_cursor_by_one_char() {
    let mut doc = doc_with("aé🦀", &[cursor(3)]);
    move_left(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(1)]);
    move_right(&mut doc, false);
    move_right(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(7)]); // 🦀 is passed whole
}

#[test]
fn a_cursor_at_an_edge_stays() {
    let mut doc = doc_with("ab", &[cursor(0), cursor(2)]);
    move_left(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(0), cursor(1)]);
    let mut doc = doc_with("ab", &[cursor(2)]);
    move_right(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(2)]);
}

#[test]
fn an_arrow_collapses_a_selection_to_its_side() {
    for selection in [Selection::new(1, 4), Selection::new(4, 1)] {
        let mut doc = doc_with("hello", &[selection]);
        move_left(&mut doc, false);
        assert_eq!(selections(&doc), [cursor(1)]);
        let mut doc = doc_with("hello", &[selection]);
        move_right(&mut doc, false);
        assert_eq!(selections(&doc), [cursor(4)]);
    }
}

#[test]
fn shift_arrows_move_the_head_and_keep_the_anchor() {
    let mut doc = doc_with("hello", &[cursor(2)]);
    move_right(&mut doc, true);
    move_right(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(2, 4)]);
    move_left(&mut doc, true);
    move_left(&mut doc, true);
    move_left(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(2, 1)]); // past the anchor: now backward
}

#[test]
fn cursors_that_meet_merge() {
    let mut doc = doc_with("ab", &[cursor(0), cursor(1)]);
    move_left(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(0)]);
    // Selections grown towards each other only touch: they stay apart.
    let mut doc = doc_with("ab", &[cursor(1), cursor(2)]);
    move_left(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(1, 0), Selection::new(2, 1)]);
}

#[test]
fn moving_between_edits_starts_a_new_undo_step() {
    let mut doc = Document::from_str("ab");
    move_right(&mut doc, false);
    type_text(&mut doc, "x");
    move_right(&mut doc, false);
    type_text(&mut doc, "y");
    doc.undo();
    assert_eq!(doc.text().to_string(), "axb");
}
