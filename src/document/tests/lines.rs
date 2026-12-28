//! Moving by lines and the goal column.

use super::*;

const LINES: &str = "a long line\nshort\nanother long line";

#[test]
fn a_cursor_comes_back_to_its_column_after_a_short_line() {
    let mut doc = doc_with(LINES, &[cursor(11)]); // end of line 0, column 11
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(17).with_goal(11)]); // the end of "short"
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(18 + 11).with_goal(11)]); // column 11 again
    move_up(&mut doc, false);
    move_up(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(11).with_goal(11)]);
}

#[test]
fn columns_are_counted_in_chars() {
    // "aé|b": column 2 (3 bytes in); below, column 2 is "xy|z".
    let mut doc = doc_with("aéb\nxyz", &[cursor(3)]);
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(5 + 2).with_goal(2)]);
    move_up(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(3).with_goal(2)]);
}

#[test]
fn past_the_first_or_last_line_goes_to_the_text_edge() {
    let mut doc = doc_with("abc\ndef", &[cursor(2)]);
    move_up(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(0).with_goal(2)]); // the goal stays
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(6).with_goal(2)]); // back in column 2
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(7).with_goal(2)]);
}

#[test]
fn an_empty_last_line_is_a_line() {
    let mut doc = doc_with("ab\n", &[cursor(1)]);
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(3).with_goal(1)]);
}

#[test]
fn a_vertical_arrow_collapses_a_selection_from_its_side() {
    // "ab[c\nde]f\nghi": up starts at column 2 of line 0, down at column 2 of line 1.
    let mut doc = doc_with("abc\ndef\nghi", &[Selection::new(2, 6)]);
    move_up(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(0).with_goal(2)]); // from line 0: to the text start
    let mut doc = doc_with("abc\ndef\nghi", &[Selection::new(2, 6)]);
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(10).with_goal(2)]);
}

#[test]
fn shift_down_selects_lines() {
    let mut doc = doc_with(LINES, &[cursor(2)]);
    move_down(&mut doc, true);
    move_down(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(2, 20).with_goal(2)]);
}

#[test]
fn other_moves_and_edits_forget_the_goal() {
    let mut doc = doc_with(LINES, &[cursor(11)]);
    move_down(&mut doc, false);
    move_left(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(16)]);
    move_down(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(18 + 4).with_goal(4)]); // the column it had, not 11
    type_text(&mut doc, "X");
    assert_eq!(selections(&doc), [cursor(23)]);
}

