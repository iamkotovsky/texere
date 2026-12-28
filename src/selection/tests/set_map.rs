//! Mapping a `SelectionSet` through a patch.

use super::*;

/// The patch of `edits` on `doc`.
fn patch(doc: &str, edits: &[(std::ops::Range<usize>, &'static str)]) -> Patch {
    Patch::from_edits(doc, edits.iter().map(|(r, t)| Edit::new(r.clone(), *t))).unwrap()
}

#[test]
fn cursors_move_past_what_they_typed() {
    // "ab|cd|ef", "!" typed at both cursors.
    let cursors = set(&[cursor(2), cursor(4)]);
    let typed = cursors.map(&patch("abcdef", &[(2..2, "!"), (4..4, "!")])).unwrap();
    assert_eq!(typed.as_slice(), [cursor(3), cursor(6)]);
}

#[test]
fn selections_shift_with_edits_around_them() {
    // "he[llo] [wor]ld", "X" inserted at 0 and between the selections.
    let words = set(&[sel(2, 5), sel(9, 6)]);
    let moved = words.map(&patch(DOC, &[(0..0, "X"), (5..6, "__")])).unwrap();
    assert_eq!(moved.as_slice(), [sel(3, 6), sel(11, 8)]);
}

#[test]
fn cursors_merge_when_the_text_between_them_goes() {
    // "ab|cd|ef": deleting "cd" brings both cursors to 2.
    let cursors = set(&[cursor(4), cursor(2), cursor(6)]);
    let merged = cursors.map(&patch("abcdef", &[(2..4, "")])).unwrap();
    assert_eq!(merged.as_slice(), [cursor(2), cursor(4)]);
    assert_eq!(merged.primary(), cursor(2)); // the primary merged into it
}

#[test]
fn a_set_past_the_document_does_not_map() {
    let set = set(&[cursor(2), sel(5, 12)]);
    assert_eq!(set.map(&patch(DOC, &[])), None);
}

