//! Property tests of `SelectionSet`.

use super::*;

/// Up to 8 cursors and selections in 0..30, and which one is primary.
fn selections() -> impl Strategy<Value = (Vec<Selection>, usize)> {
    let one = prop_oneof![
        (0..30usize).prop_map(Selection::cursor),
        (0..30usize, 0..30usize).prop_map(|(a, h)| Selection::new(a, h)),
    ];
    prop::collection::vec(one, 1..8).prop_flat_map(|v| {
        let n = v.len();
        (Just(v), 0..n)
    })
}

/// The bytes the selections cover.
fn covered(selections: &[Selection]) -> std::collections::BTreeSet<usize> {
    selections.iter().flat_map(|s| s.range()).collect()
}

/// Is `inner` inside `outer` or at its edge?
fn within(inner: Selection, outer: Selection) -> bool {
    outer.start() <= inner.start() && inner.end() <= outer.end()
}

proptest! {
    #[test]
    fn normalizing_keeps_the_invariants_and_loses_nothing((input, p) in selections()) {
        let mut others = input.clone();
        let primary = others.remove(p);
        let set = SelectionSet::new(primary, others);
        let out = set.as_slice();

        // Sorted, and no two neighbours that should have merged.
        for pair in out.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            prop_assert!(a.end() <= b.start(), "{a:?} {b:?}");
            prop_assert!(a.end() < b.start() || (!a.is_cursor() && !b.is_cursor()), "{a:?} {b:?}");
        }
        // The same bytes selected, and every input inside some selection.
        prop_assert_eq!(covered(out), covered(&input));
        for s in &input {
            prop_assert!(out.iter().any(|o| within(*s, *o)), "{s:?} lost in {out:?}");
        }
        prop_assert!(within(primary, set.primary()));
        // Normalizing again changes nothing.
        let again = SelectionSet::new(set.primary(), out.iter().copied().enumerate()
            .filter(|&(i, _)| i != set.primary_index()).map(|(_, s)| s));
        prop_assert_eq!(again, set.clone());
    }

    /// The one-pass mapping gives what mapping each selection on its own
    /// and building a set from the results gives.
    #[test]
    fn mapping_the_set_is_mapping_each_selection((doc, input) in doc_and_selections(), raw in raw_edits()) {
        let patch = Patch::from_edits(doc.as_str(), make_edits(&doc, raw)).unwrap();
        let set = set(&input);
        let each: Vec<Selection> = set.iter().map(|s| s.map(&patch).unwrap()).collect();
        let primary = each[set.primary_index()];
        let others = each.iter().copied().enumerate()
            .filter(|&(i, _)| i != set.primary_index()).map(|(_, s)| s);
        prop_assert_eq!(set.map(&patch), Some(SelectionSet::new(primary, others)));
    }

    /// Mapped through two patches one after the other, or once through
    /// their composition: one place, where no deletion touches its ends
    /// (see `touches_a_delete`).
    #[test]
    fn mapping_through_a_composition_is_mapping_through_each(
        (doc, input) in doc_and_selections(), raw_a in raw_edits(), raw_b in raw_edits(),
    ) {
        let a = Patch::from_edits(doc.as_str(), make_edits(&doc, raw_a)).unwrap();
        let doc1 = a.apply(&doc).unwrap();
        let b = Patch::from_edits(doc1.as_str(), make_edits(&doc1, raw_b)).unwrap();
        let ab = a.compose(&b).unwrap();
        for s in input {
            let Some(mid) = s.map(&a) else { continue };
            if [s.anchor, s.head].iter().any(|&p| touches_a_delete(&a, p))
                || [mid.anchor, mid.head].iter().any(|&p| touches_a_delete(&b, p))
            {
                continue;
            }
            let step_by_step = mid.map(&b);
            prop_assert_eq!(s.map(&ab), step_by_step, "{:?}", s);
        }
    }

    /// The whole loop on a tree: typing replaces every selection, and
    /// leaves only cursors, each right after a copy of what was typed.
    #[test]
    fn typing_leaves_a_cursor_after_every_copy(
        (doc, input) in doc_and_selections(),
        typed in text(3),
    ) {
        let mut tree = PieceTree::from_str(&doc);
        let set = set(&input);
        let expected = Patch::from_edits(doc.as_str(), typing(&set, &typed)).unwrap().apply(&doc).unwrap();
        let after = type_text(&mut tree, &set, &typed);
        let new_doc = tree.to_string();
        prop_assert_eq!(&new_doc, &expected);
        prop_assert!(after.len() <= set.len());
        for s in after.iter() {
            prop_assert!(s.is_cursor(), "{s:?}");
            prop_assert_eq!(&new_doc[s.head - typed.len()..s.head], typed.as_str());
        }
    }
}
