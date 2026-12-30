//! Property tests: patches against strings.

use super::*;
use crate::testing::{char_boundaries, make_edits, raw_edits, text, touches_a_delete};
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
    fn mapping_through_a_composition_is_mapping_through_each((doc, a, b) in doc_and_two_patches()) {
        // For positions no deletion touches. Inside deleted text, or at
        // either end, the path matters: composing merges a later insert into an
        // earlier delete, and canonical form puts that insert first.
        let ab = a.compose(&b).unwrap();
        for p in char_boundaries(&doc) {
            for assoc in [Assoc::Before, Assoc::After] {
                let Some(q) = a.map_pos(p, assoc) else { continue };
                if touches_a_delete(&a, p) || touches_a_delete(&b, q) {
                    continue;
                }
                let step_by_step = b.map_pos(q, assoc);
                prop_assert_eq!(ab.map_pos(p, assoc), step_by_step, "position {} {:?}", p, assoc);
            }
        }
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

proptest! {
    /// `Ops` is an `ExactSizeIterator`: the length it reports is the
    /// number of ops it yields.
    #[test]
    fn ops_know_their_length((doc, edits) in doc_and_edits()) {
        let patch = Patch::from_edits(&doc, edits).unwrap();
        let ops = patch.ops();
        prop_assert_eq!(ops.len(), ops.count());
    }
}
