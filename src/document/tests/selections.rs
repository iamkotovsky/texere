//! Selections set from outside: snapped, merged, added.

use super::*;

#[test]
fn positions_from_outside_are_snapped() {
    // "aé🦀" (boundaries 0, 1, 3, 7): 2 is inside é, 5 inside 🦀.
    let mut doc = Document::from_str("aé🦀");
    doc.set_selections(SelectionSet::new(Selection::new(2, 99), [cursor(0)]));
    assert_eq!(selections(&doc), [cursor(0), Selection::new(1, 7)]);
    assert_eq!(doc.selections().primary(), Selection::new(1, 7));
}

#[test]
fn selections_that_meet_after_snapping_merge() {
    let mut doc = Document::from_str("ab");
    doc.set_selections(SelectionSet::new(cursor(5), [cursor(9)])); // both past the end
    assert_eq!(selections(&doc), [cursor(2)]);
}

#[test]
fn an_added_cursor_becomes_the_primary() {
    let mut doc = doc_with("ab cd ef", &[cursor(0)]);
    doc.add_cursor(4);
    doc.add_cursor(99);
    assert_eq!(selections(&doc), [cursor(0), cursor(4), cursor(8)]);
    assert_eq!(doc.selections().primary(), cursor(8));
    type_text(&mut doc, "!");
    assert_eq!(doc.text().to_string(), "!ab c!d ef!");
}

#[test]
fn a_cursor_added_inside_a_selection_merges_into_it() {
    let mut doc = doc_with("hello", &[Selection::new(1, 4), cursor(5)]);
    doc.add_cursor(2);
    assert_eq!(selections(&doc), [Selection::new(1, 4), cursor(5)]);
    assert_eq!(doc.selections().primary(), Selection::new(1, 4)); // the merged one
}

#[test]
fn set_selections_keeps_goal_columns() {
    // Restoring saved selections, say on switching back to a tab: the
    // goal comes back with them, even where a position was snapped.
    let mut doc = Document::from_str("abcdef\nab\nabcdef");
    doc.set_selections(SelectionSet::single(cursor(9).with_goal(4)));
    assert_eq!(doc.selections().primary(), cursor(9).with_goal(4));
    doc.run(go(Down));
    assert_eq!(doc.selections().primary().head, 14); // column 4 of the last line

    doc.set_selections(SelectionSet::single(cursor(99).with_goal(4)));
    assert_eq!(doc.selections().primary(), cursor(16).with_goal(4));
}
