//! Typing at a `SelectionSet`.

use super::*;

#[test]
fn edits_replace_every_selection() {
    // "ab|cd [ef]"
    let set = set(&[cursor(2), sel(7, 5)]);
    let edits: Vec<Edit<'_>> = set.edits("!").collect();
    assert_eq!(edits, [Edit::new(2..2, "!"), Edit::new(5..7, "!")]);
    let patch = Patch::from_edits("abcd ef", edits).unwrap();
    assert_eq!(patch.apply("abcd ef").unwrap(), "ab!cd !");
}

#[test]
fn typing_with_two_cursors_on_a_tree() {
    let mut tree = PieceTree::from_str("abcdef");
    let mut cursors = set(&[cursor(2), cursor(4)]);
    for key in ["!", "?"] {
        cursors = type_text(&mut tree, &cursors, key);
    }
    assert_eq!(tree.to_string(), "ab!?cd!?ef");
    assert_eq!(cursors.as_slice(), [cursor(4), cursor(8)]);
}

#[test]
fn typing_over_touching_selections_leaves_one_cursor() {
    // "he[llo][ wo]rld": both replaced, both cursors end up after "xx".
    let mut tree = PieceTree::from_str(DOC);
    let typed = type_text(&mut tree, &set(&[sel(2, 5), sel(5, 8)]), "x");
    assert_eq!(tree.to_string(), "hexxrld");
    assert_eq!(typed.as_slice(), [cursor(4)]);
}
