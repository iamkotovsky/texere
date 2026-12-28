//! `TextSource`: building from a document that isn't a `str`.

use super::*;

/// A document that is not a `str`: text split into chunks, the way a
/// piece table holds it. If `from_edits` and `invert` used anything but
/// the `TextSource` methods, this wouldn't compile.
struct Chunked(Vec<&'static str>);

impl Chunked {
    fn joined(&self) -> String {
        self.0.concat()
    }
}

impl TextSource for Chunked {
    fn len(&self) -> usize {
        self.0.iter().map(|chunk| chunk.len()).sum()
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.joined().is_char_boundary(offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        out.push_str(&self.joined()[range]);
    }
}

#[test]
fn any_text_source_gives_the_same_patch() {
    let doc = Chunked(vec!["foo ", "b", "ar baz"]);
    let edits = || [Edit::new(4..7, "qux"), Edit::new(8..11, "")];
    let from_chunks = Patch::from_edits(&doc, edits()).unwrap();
    let from_str = Patch::from_edits(doc.joined().as_str(), edits()).unwrap();
    assert_eq!(from_chunks, from_str);
    // The inverse reads the deleted text through `slice_into`.
    assert_eq!(from_chunks.invert(&doc), from_str.invert(doc.joined().as_str()));
    assert_eq!(
        Patch::from_edits(&doc, [Edit::new(0..99, "")]),
        Err(EditError::OutOfBounds { end: 99, len: 11 })
    );
}

#[test]
fn strings_and_references_are_text_sources() {
    let edits = || [Edit::new(1..2, "x")];
    let s: &str = "abc";
    let owned = String::from(s);
    let expected = Patch::from_edits(s, edits()).unwrap();
    assert_eq!(Patch::from_edits(&owned, edits()), Ok(expected.clone()));
    assert_eq!(Patch::from_edits(&s, edits()), Ok(expected)); // &&str
}
