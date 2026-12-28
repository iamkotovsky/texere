//! `invert`.

use super::*;

#[test]
fn invert_replace() {
    let doc = "foo bar baz";
    let patch = Patch::from_edits(doc, [Edit::new(4..7, "qux")]).unwrap();
    let inv = patch.invert(doc).unwrap();

    let mut expected = Patch::new();
    expected.retain(4);
    expected.insert("bar");
    expected.delete(3);
    expected.retain(4);

    assert_eq!(inv, expected);
    assert_eq!(inv.apply("foo qux baz"), Ok(doc.to_string()));
}

#[test]
fn invert_needs_the_old_document() {
    let patch = Patch::from_edits("abc", [Edit::new(0..1, "")]).unwrap();
    // "bc" is the NEW document; the inverse must be built from "abc".
    assert_eq!(
        patch.invert("bc"),
        Err(ApplyError::LengthMismatch { expected: 3, actual: 2 })
    );
}
