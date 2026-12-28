//! Modifiers: `when`, `fallback`, `collapse`.

use super::*;

#[test]
fn when_runs_the_op_only_where_the_guard_holds() {
    let mut doc = Document::from_str("abcdefgh");
    doc.set_selections(SelectionSet::new(Selection::cursor(1), [Selection::new(3, 5)]));
    doc.run(go(Right).when(is_cursor));
    assert_eq!(selections_of(&doc), [Selection::cursor(2), Selection::new(3, 5)]); // the selection stays
    doc.run(go(Right).when(is_cursor).otherwise(collapse(End)));
    assert_eq!(selections_of(&doc), [Selection::cursor(3), Selection::cursor(5)]);
}

#[test]
fn collapse_goes_to_one_end() {
    let back = Selection::new(5, 2); // anchor 5, head 2
    for (side, at) in [(Start, 2), (End, 5), (Head, 2), (Anchor, 5)] {
        assert_eq!(selection_after("hello world", back, collapse(side)), Selection::cursor(at));
    }
}

#[test]
fn on_head_is_extend() {
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after("hello world", sel, go(Right).on(Head)), selection_after("hello world", sel, go(Right).extend()));
}

#[test]
fn fallback_runs_where_the_op_changed_nothing() {
    // `until` fails on the first cursor only: the fallback moves just it.
    let mut doc = doc_with("ab cd x", &[0, 3]);
    doc.run(go(Right).until('x').when(|s: &Selection| s.head > 0).fallback(go(Right).by(2)));
    assert_eq!(heads(&doc), [2, 6]);
}

#[test]
fn smart_home_toggles_between_the_indentation_and_the_line_start() {
    let home = go(LineStart).over(' ').fallback(go(LineStart));
    let mut doc = doc_with("    let x\n    y", &[9]);
    for want in [4, 0, 4, 0] {
        doc.run(home);
        assert_eq!(heads(&doc), [want]);
    }
    // After a vertical move the cursor has a goal column; landing where it
    // is still counts as unchanged, so Home still toggles.
    let mut doc = doc_with("    let x\n    y", &[15]);
    doc.run(go(Up)); // to column 5 on the first line, goal 5
    doc.run(go(LineStart).over(' ')); // to 4
    doc.run(go(Down)); // to 14, the end of "    y", goal 4
    doc.run(go(Up)); // back to 4, with goal 4
    doc.run(home);
    assert_eq!(heads(&doc), [0]);
}
