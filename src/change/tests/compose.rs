//! `compose`.

use super::*;

#[test]
fn compose_two_inserts() {
    let a = Patch::from_edits("hello", [Edit::new(5..5, "!")]).unwrap();
    let b = Patch::from_edits("hello!", [Edit::new(6..6, "?")]).unwrap();
    let ab = a.compose(&b).unwrap();
    assert_eq!(ops(&ab), [Retain(5), Insert("!?")]);
}

#[test]
fn compose_delete_of_inserted_text_cancels() {
    // "xy" → "abcxy" → "acxy": b deletes the "b" that a inserted.
    let a = Patch::from_edits("xy", [Edit::new(0..0, "abc")]).unwrap();
    let b = Patch::from_edits("abcxy", [Edit::new(1..2, "")]).unwrap();
    let ab = a.compose(&b).unwrap();
    assert_eq!(ops(&ab), [Insert("ac"), Retain(2)]);
}

#[test]
fn compose_deletes_from_both_sides() {
    // "abcdef" → "abef" → "af"
    let a = Patch::from_edits("abcdef", [Edit::new(2..4, "")]).unwrap();
    let b = Patch::from_edits("abef", [Edit::new(1..3, "")]).unwrap();
    let ab = a.compose(&b).unwrap();
    assert_eq!(ops(&ab), [Retain(1), Delete(4), Retain(1)]);
}

#[test]
fn compose_length_mismatch() {
    let a = Patch::from_edits("abc", []).unwrap(); // produces 3 bytes
    let b = Patch::from_edits("ab", []).unwrap(); // expects 2 bytes
    assert_eq!(
        a.compose(&b),
        Err(ApplyError::LengthMismatch { expected: 2, actual: 3 })
    );
}

#[test]
fn compose_split_inside_inserted_char() {
    // a inserts "é" (2 bytes); b, built by hand, cuts it in half.
    let a = Patch::from_edits("", [Edit::new(0..0, "é")]).unwrap();
    let mut b = Patch::new();
    b.retain(1);
    b.delete(1);
    assert_eq!(a.compose(&b), Err(ApplyError::NotCharBoundary(1)));
}
