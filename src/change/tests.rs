//! Tests for `Patch`.

use super::*;
use Operation::*;

/// The operations of `patch`, collected to compare them.
fn ops(patch: &Patch) -> Vec<Operation<'_>> {
    patch.ops().collect()
}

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

// ---- from_edits ----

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

// ---- invert ----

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

// ---- map_pos ----

use Assoc::{After, Before};

#[test]
fn map_pos_two_cursors_typing() {
    // "hello world" with cursors at 5 and 11, type "!" at both.
    let patch = Patch::from_edits("hello world", [Edit::new(5..5, "!"), Edit::new(11..11, "!")])
        .unwrap();
    // The typing cursors move past their "!".
    assert_eq!(patch.map_pos(5, After), Some(6));
    assert_eq!(patch.map_pos(11, After), Some(13));
    // Before: stay in front of the own "!", but still shift by the first one.
    assert_eq!(patch.map_pos(5, Before), Some(5));
    assert_eq!(patch.map_pos(11, Before), Some(12));
}

#[test]
fn map_pos_around_a_replacement() {
    // "foo bar baz" → "foo qux baz"
    let patch = Patch::from_edits("foo bar baz", [Edit::new(4..7, "qux")]).unwrap();
    assert_eq!(patch.map_pos(2, After), Some(2)); // before: unchanged
    assert_eq!(patch.map_pos(4, Before), Some(4)); // at start: front of "qux"
    assert_eq!(patch.map_pos(4, After), Some(7)); // at start: end of "qux"
    assert_eq!(patch.map_pos(5, Before), Some(7)); // inside deleted: end of "qux"
    assert_eq!(patch.map_pos(7, Before), Some(7)); // right after deleted text
    assert_eq!(patch.map_pos(9, After), Some(9)); // after: shifted by 3 - 3 = 0
}

#[test]
fn map_pos_around_a_delete() {
    // "abcdef" → "aef"
    let patch = Patch::from_edits("abcdef", [Edit::new(1..4, "")]).unwrap();
    assert_eq!(patch.map_pos(1, After), Some(1));
    assert_eq!(patch.map_pos(2, After), Some(1)); // inside: collapses
    assert_eq!(patch.map_pos(4, After), Some(1));
    assert_eq!(patch.map_pos(5, After), Some(2)); // after: shifted by -3
    assert_eq!(patch.map_pos(6, After), Some(3)); // end of document
}

#[test]
fn map_pos_out_of_bounds() {
    let patch = Patch::from_edits("abc", []).unwrap();
    assert_eq!(patch.map_pos(3, After), Some(3));
    assert_eq!(patch.map_pos(4, After), None);
}

// ---- map_positions ----

/// `map_positions` on a copy of `positions`.
fn mapped(patch: &Patch, positions: &[usize], assoc: Assoc) -> Option<Vec<usize>> {
    let mut positions = positions.to_vec();
    patch.map_positions(&mut positions, assoc)?;
    Some(positions)
}

#[test]
fn map_positions_three_cursors_typing() {
    // The example from the docs, with a third cursor.
    let edits = [2, 5, 8].map(|p| Edit::new(p..p, "x"));
    let patch = Patch::from_edits("aaaaaaaaaa", edits).unwrap();
    assert_eq!(mapped(&patch, &[2, 5, 8], After), Some(vec![3, 7, 11]));
    // Before: in front of the own "x", shifted by the earlier ones.
    assert_eq!(mapped(&patch, &[2, 5, 8], Before), Some(vec![2, 6, 10]));
}

#[test]
fn map_positions_around_a_replacement() {
    // "foo bar baz" → "foo qux baz", the cases of map_pos_around_a_replacement.
    let patch = Patch::from_edits("foo bar baz", [Edit::new(4..7, "qux")]).unwrap();
    assert_eq!(mapped(&patch, &[2, 4, 5, 7, 9], Before), Some(vec![2, 4, 7, 7, 9]));
    assert_eq!(mapped(&patch, &[2, 4, 5, 7, 9], After), Some(vec![2, 7, 7, 7, 9]));
}

#[test]
fn map_positions_with_duplicates() {
    // Two cursors at the same place move together.
    let patch = Patch::from_edits("abc", [Edit::new(1..1, "X")]).unwrap();
    assert_eq!(mapped(&patch, &[1, 1, 3, 3], After), Some(vec![2, 2, 4, 4]));
    assert_eq!(mapped(&patch, &[1, 1], Before), Some(vec![1, 1]));
}

#[test]
fn map_positions_empty_and_identity() {
    let patch = Patch::from_edits("abc", []).unwrap();
    assert_eq!(mapped(&patch, &[], After), Some(vec![]));
    assert_eq!(mapped(&patch, &[0, 1, 2, 3], After), Some(vec![0, 1, 2, 3]));
}

#[test]
fn map_positions_out_of_bounds_changes_nothing() {
    let patch = Patch::from_edits("abc", [Edit::new(0..0, "X")]).unwrap();
    let mut positions = vec![0, 2, 4];
    assert_eq!(patch.map_positions(&mut positions, After), None);
    // Not half-mapped: the valid positions before 4 are untouched too.
    assert_eq!(positions, [0, 2, 4]);
}

// ---- compose ----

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

// ---- TextSource ----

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

// ---- property tests ----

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

mod props {
    use super::*;
    use crate::testing::{char_boundaries, make_edits, raw_edits, text};
    use proptest::prelude::*;
    use proptest::test_runner::TestCaseError;

    /// A random document and a *valid* edit list for it.
    fn doc_and_edits() -> impl Strategy<Value = (String, Vec<Edit<'static>>)> {
        (text(40), raw_edits()).prop_map(|(doc, raw)| {
            let edits = make_edits(&doc, raw);
            (doc, edits)
        })
    }

    /// A random document and two changes in a row: `a` for the
    /// document, `b` for the document `a` produces.
    fn doc_and_two_patches() -> impl Strategy<Value = (String, Patch, Patch)> {
        (doc_and_edits(), raw_edits()).prop_map(|((doc, edits_a), raw_b)| {
            let a = Patch::from_edits(&doc, edits_a).unwrap();
            let doc1 = a.apply(&doc).unwrap();
            let b = Patch::from_edits(&doc1, make_edits(&doc1, raw_b)).unwrap();
            (doc, a, b)
        })
    }

    /// The model: apply edits straight to a `String`, last edit
    /// first, so earlier offsets are not shifted by later edits.
    fn apply_to_string(doc: &str, edits: &[Edit<'_>]) -> String {
        let mut s = doc.to_string();
        for e in edits.iter().rev() {
            s.replace_range(e.range.clone(), &e.text);
        }
        s
    }

    /// Checks the canonical-form invariants of `Patch`.
    fn check_canonical(patch: &Patch) -> Result<(), TestCaseError> {
        for op in patch.ops() {
            let empty = match op {
                Retain(n) | Delete(n) => n == 0,
                Insert(t) => t.is_empty(),
            };
            prop_assert!(!empty, "empty op in {:?}", ops(patch));
        }
        for pair in ops(patch).windows(2) {
            let same_kind = std::mem::discriminant(&pair[0]) == std::mem::discriminant(&pair[1]);
            prop_assert!(!same_kind, "same-kind neighbours in {:?}", ops(patch));
            prop_assert!(
                !matches!(pair, [Delete(_), Insert(_)]),
                "Delete before Insert in {:?}",
                ops(patch)
            );
        }
        // The Inserts' texts are the text buffer, exactly.
        let inserted: String = patch
            .ops()
            .filter_map(|op| if let Insert(t) = op { Some(t) } else { None })
            .collect();
        prop_assert_eq!(&inserted, &patch.text);
        Ok(())
    }

    proptest! {
        /// The identity is exactly the patch without inserts and deletes,
        /// and it leaves the document as it is.
        #[test]
        fn the_identity_has_no_inserts_or_deletes((doc, edits) in doc_and_edits()) {
            let patch = Patch::from_edits(&doc, edits).unwrap();
            let only_retains = patch.ops().all(|op| matches!(op, Retain(_)));
            prop_assert_eq!(patch.is_identity(), only_retains);
            if patch.is_identity() {
                prop_assert_eq!(patch.apply(&doc), Ok(doc));
            }
        }

        #[test]
        fn from_edits_then_apply_matches_model((doc, edits) in doc_and_edits()) {
            let expected = apply_to_string(&doc, &edits);
            let patch = Patch::from_edits(&doc, edits).unwrap();

            prop_assert_eq!(patch.len_before(), doc.len());
            prop_assert_eq!(patch.len_after(), expected.len());
            check_canonical(&patch)?;
            prop_assert_eq!(patch.apply(&doc), Ok(expected));
        }

        #[test]
        fn invert_undoes_apply((doc, edits) in doc_and_edits()) {
            let patch = Patch::from_edits(&doc, edits).unwrap();
            let new = patch.apply(&doc).unwrap();
            let inv = patch.invert(&doc).unwrap();

            // The inverse goes new → old, so the lengths swap.
            prop_assert_eq!(inv.len_before(), patch.len_after());
            prop_assert_eq!(inv.len_after(), patch.len_before());
            check_canonical(&inv)?;

            // Undo restores the old document exactly.
            prop_assert_eq!(inv.apply(&new), Ok(doc));

            // Inverting twice gives back the original change.
            prop_assert_eq!(inv.invert(&new), Ok(patch));
        }

        #[test]
        fn map_pos_stays_valid_and_ordered((doc, edits) in doc_and_edits()) {
            let patch = Patch::from_edits(&doc, edits).unwrap();
            let new = patch.apply(&doc).unwrap();

            for assoc in [Before, After] {
                let mapped: Vec<usize> = char_boundaries(&doc)
                    .into_iter()
                    .map(|p| patch.map_pos(p, assoc).unwrap())
                    .collect();
                for &m in &mapped {
                    // Lands on a char boundary inside the new document.
                    prop_assert!(new.is_char_boundary(m), "{m} in {new:?}");
                }
                // Order is kept: cursors that were sorted stay sorted.
                prop_assert!(mapped.is_sorted(), "{mapped:?}");
            }
        }

        #[test]
        fn map_positions_matches_map_pos(
            (doc, edits) in doc_and_edits(),
            seeds in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        ) {
            let patch = Patch::from_edits(&doc, edits).unwrap();
            // Sorted positions anywhere in 0..=len, duplicates included.
            let mut positions: Vec<usize> =
                seeds.iter().map(|s| s.index(doc.len() + 1)).collect();
            positions.sort_unstable();

            for assoc in [Before, After] {
                // The model: map_pos on each position by itself.
                let expected: Vec<usize> = positions
                    .iter()
                    .map(|&p| patch.map_pos(p, assoc).unwrap())
                    .collect();
                prop_assert_eq!(mapped(&patch, &positions, assoc), Some(expected));
            }
        }

        #[test]
        fn after_keeps_the_char_under_the_cursor((doc, edits) in doc_and_edits()) {
            let patch = Patch::from_edits(&doc, edits.clone()).unwrap();
            let new = patch.apply(&doc).unwrap();

            for p in char_boundaries(&doc) {
                if edits.iter().any(|e| e.range.contains(&p)) {
                    continue; // the char at p was deleted
                }
                let m = patch.map_pos(p, After).unwrap();
                // Same char (or both at the end of the document).
                prop_assert_eq!(doc[p..].chars().next(), new[m..].chars().next());
            }
        }

        #[test]
        fn assoc_only_matters_at_edits((doc, edits) in doc_and_edits()) {
            let patch = Patch::from_edits(&doc, edits.clone()).unwrap();

            for p in char_boundaries(&doc) {
                let before = patch.map_pos(p, Before).unwrap();
                let after = patch.map_pos(p, After).unwrap();
                prop_assert!(before <= after);

                let touched = edits.iter().any(|e| e.range.start <= p && p <= e.range.end);
                if !touched {
                    prop_assert_eq!(before, after);
                }
            }
        }

        #[test]
        fn compose_equals_applying_one_after_another((doc, a, b) in doc_and_two_patches()) {
            let ab = a.compose(&b).unwrap();
            let expected = b.apply(&a.apply(&doc).unwrap()).unwrap();

            prop_assert_eq!(ab.len_before(), a.len_before());
            prop_assert_eq!(ab.len_after(), b.len_after());
            check_canonical(&ab)?;
            prop_assert_eq!(ab.apply(&doc), Ok(expected));
        }

        #[test]
        fn inverses_compose_in_reverse_order((doc, a, b) in doc_and_two_patches()) {
            let doc1 = a.apply(&doc).unwrap();
            let doc2 = b.apply(&doc1).unwrap();
            let inv_a = a.invert(&doc).unwrap();
            let inv_b = b.invert(&doc1).unwrap();

            // Undo "a then b" = undo b, then undo a.
            let undo = inv_b.compose(&inv_a).unwrap();
            prop_assert_eq!(undo.apply(&doc2), Ok(doc.clone()));

            // Same effect as inverting the composed change.
            let ab = a.compose(&b).unwrap();
            prop_assert_eq!(ab.invert(&doc).unwrap().apply(&doc2), Ok(doc));
        }
    }
}
