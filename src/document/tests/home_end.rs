//! Home, End, and the text edges.

use super::*;

#[test]
fn home_and_end_go_to_the_line_edges() {
    // Cursors on lines 0 and 1 of "ab cd\nef gh".
    let mut doc = doc_with("ab cd\nef gh", &[cursor(3), cursor(8)]);
    move_line_end(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(5), cursor(11)]); // before the \n, and the text end
    move_line_start(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(0), cursor(6)]);
}

#[test]
fn shift_home_and_end_select_to_the_line_edges() {
    let mut doc = doc_with("ab cd\nef", &[cursor(3)]);
    move_line_start(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(3, 0)]);
    move_line_end(&mut doc, true);
    assert_eq!(selections(&doc), [Selection::new(3, 5)]);
}

#[test]
fn home_collapses_a_selection_at_the_line_start() {
    // "a[b\ncd]": the head is on line 1, so Home goes to its start.
    let mut doc = doc_with("ab\ncd", &[Selection::new(1, 5)]);
    move_line_start(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(3)]);
}

#[test]
fn text_start_and_end_bring_all_cursors_together() {
    let mut doc = doc_with("ab\ncd", &[cursor(1), cursor(4)]);
    move_text_end(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(5)]);
    let mut doc = doc_with("ab\ncd", &[cursor(1), cursor(4)]);
    move_text_start(&mut doc, true); // anchors stay: two selections, which overlap and merge
    assert_eq!(selections(&doc), [Selection::new(4, 0)]);
}

#[test]
fn home_and_end_forget_the_goal() {
    let mut doc = doc_with("abcd\nab", &[cursor(4)]);
    move_down(&mut doc, false); // goal 4, at the end of "ab"
    move_line_start(&mut doc, false);
    assert_eq!(selections(&doc), [cursor(5)]);
}
