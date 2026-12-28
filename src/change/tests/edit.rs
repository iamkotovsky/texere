//! `from_edits`: patches from edit lists.

use super::*;

#[test]
fn no_edits_is_identity() {
    let patch = Patch::from_edits("hello", []).unwrap();
    assert_eq!(ops(&patch), [Retain(5)]);
    assert_eq!(patch.apply("hello"), Ok("hello".to_string()));
}

#[test]
fn from_edits_matches_manual_builder() {
    let doc = "hello world";
    let patch = Patch::from_edits(doc, [Edit::new(5..5, "!"), Edit::new(11..11, "!")]).unwrap();

    let mut manual = Patch::new();
    manual.retain(5);
    manual.insert("!");
    manual.retain(6);
    manual.insert("!");

    assert_eq!(patch, manual);
    assert_eq!(patch.apply(doc), Ok("hello! world!".to_string()));
}

#[test]
fn from_edits_replace_and_delete() {
    let doc = "foo bar baz";
    let patch = Patch::from_edits(doc, [Edit::new(4..7, "qux"), Edit::new(7..11, "")]).unwrap();
    assert_eq!(patch.apply(doc), Ok("foo qux".to_string()));
}

#[test]
fn edits_at_document_start_and_end() {
    let doc = "abc";
    let patch = Patch::from_edits(doc, [Edit::new(0..0, "<"), Edit::new(3..3, ">")]).unwrap();
    assert_eq!(patch.apply(doc), Ok("<abc>".to_string()));
}

#[test]
fn inserts_at_same_offset_keep_their_order() {
    let doc = "ab";
    let patch = Patch::from_edits(doc, [Edit::new(1..1, "x"), Edit::new(1..1, "y")]).unwrap();
    assert_eq!(patch.apply(doc), Ok("axyb".to_string()));
}

#[test]
fn edits_on_multibyte_chars() {
    let doc = "aéb"; // a=0, é=1..3, b=3
    let patch = Patch::from_edits(doc, [Edit::new(1..3, "🦀")]).unwrap();
    assert_eq!(patch.apply(doc), Ok("a🦀b".to_string()));
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn reversed_range_is_an_error() {
    let err = Patch::from_edits("hello", [Edit::new(3..1, "")]);
    assert_eq!(err, Err(EditError::ReversedRange { start: 3, end: 1 }));
}

#[test]
fn out_of_bounds_is_an_error() {
    let err = Patch::from_edits("hello", [Edit::new(4..6, "")]);
    assert_eq!(err, Err(EditError::OutOfBounds { end: 6, len: 5 }));
}

#[test]
fn overlapping_edits_are_an_error() {
    let err = Patch::from_edits("hello", [Edit::new(0..3, ""), Edit::new(2..4, "")]);
    assert_eq!(err, Err(EditError::Overlap { start: 2, previous_end: 3 }));
}

#[test]
fn unsorted_edits_are_an_error() {
    let err = Patch::from_edits("hello", [Edit::new(4..4, "x"), Edit::new(1..1, "y")]);
    assert_eq!(err, Err(EditError::Overlap { start: 1, previous_end: 4 }));
}

#[test]
fn edit_inside_a_char_is_an_error() {
    // "é" is bytes 0..2; offset 1 is inside it.
    let start = Patch::from_edits("é", [Edit::new(1..2, "")]);
    assert_eq!(start, Err(EditError::NotCharBoundary(1)));

    let end = Patch::from_edits("é", [Edit::new(0..1, "")]);
    assert_eq!(end, Err(EditError::NotCharBoundary(1)));
}
