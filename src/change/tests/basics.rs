//! Building patches, applying them, and their errors.

use super::*;

#[test]
fn empty_patch_on_empty_doc() {
    let patch = Patch::new();
    assert_eq!(patch.apply(""), Ok("".to_string()));
}

#[test]
fn two_cursors_insert() {
    let mut patch = Patch::new();
    patch.retain(5);
    patch.insert("!");
    patch.retain(6);
    patch.insert("!");
    assert_eq!(patch.len_before(), 11);
    assert_eq!(patch.len_after(), 13);
    assert_eq!(patch.apply("hello world"), Ok("hello! world!".to_string()));
}

#[test]
fn replace() {
    let mut patch = Patch::new();
    patch.retain(4);
    patch.delete(3);
    patch.insert("qux");
    patch.retain(4);
    assert_eq!(patch.apply("foo bar baz"), Ok("foo qux baz".to_string()));
}

#[test]
fn neighbours_of_same_kind_merge() {
    let mut patch = Patch::new();
    patch.retain(2);
    patch.retain(3);
    patch.insert("a");
    patch.insert("b");
    assert_eq!(ops(&patch), [Retain(5), Insert("ab")]);
}

#[test]
fn insert_goes_before_delete() {
    let mut a = Patch::new();
    a.delete(3);
    a.insert("x");

    let mut b = Patch::new();
    b.insert("x");
    b.delete(3);

    assert_eq!(ops(&a), [Insert("x"), Delete(3)]);
    assert_eq!(a, b);
}

#[test]
fn empty_ops_are_skipped() {
    let mut patch = Patch::new();
    patch.retain(0);
    patch.delete(0);
    patch.insert("");
    assert_eq!(patch.ops().len(), 0);
}

#[test]
fn wrong_document_length_is_an_error() {
    let mut patch = Patch::new();
    patch.retain(3);
    assert_eq!(
        patch.apply("hello"),
        Err(ApplyError::LengthMismatch { expected: 3, actual: 5 })
    );
}

#[test]
fn retain_inside_a_char_is_an_error() {
    // "é" is 2 bytes: [0xC3, 0xA9]. Offset 1 is inside it.
    let mut patch = Patch::new();
    patch.retain(1);
    patch.delete(1);
    assert_eq!(patch.apply("é"), Err(ApplyError::NotCharBoundary(1)));
}

#[test]
fn delete_inside_a_char_is_an_error() {
    let mut patch = Patch::new();
    patch.delete(1);
    patch.retain(1);
    assert_eq!(patch.apply("é"), Err(ApplyError::NotCharBoundary(1)));
}

#[test]
fn an_identity_patch_changes_nothing() {
    assert!(Patch::new().is_identity()); // for an empty document
    assert!(Patch::from_edits("hello", []).unwrap().is_identity());
    // Inserting nothing and deleting nothing are no edits at all.
    let nothing = [Edit::new(1..1, ""), Edit::new(3..3, "")];
    assert!(Patch::from_edits("hello", nothing).unwrap().is_identity());
    assert!(!Patch::from_edits("hello", [Edit::new(5..5, "!")]).unwrap().is_identity());
    // Replacing "h" with "h" is an edit, though the text stays the same.
    assert!(!Patch::from_edits("hello", [Edit::new(0..1, "h")]).unwrap().is_identity());
}

#[test]
fn size_counts_the_ops_and_the_inserted_text() {
    assert_eq!(Patch::new().size(), 0);
    // Retain(2) Insert("héllo") Delete(1) Retain(2): 4 ops, 6 bytes of text.
    let patch = Patch::from_edits("abcde", [Edit::new(2..3, "héllo")]).unwrap();
    assert_eq!(ops(&patch).len(), 4);
    assert_eq!(patch.size(), 4 * 16 + "héllo".len());
}
