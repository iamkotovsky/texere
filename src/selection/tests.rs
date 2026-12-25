use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::change::Edit;
use crate::text::PieceTree;
use crate::testing::{char_boundaries, make_edits, raw_edits, text};

#[test]
fn a_cursor_is_an_empty_selection() {
    let cursor = Selection::cursor(4);
    assert_eq!(cursor, Selection::new(4, 4));
    assert!(cursor.is_cursor());
    assert!(!cursor.is_backward());
    assert_eq!(cursor.range(), 4..4);
    assert_eq!(cursor.len(), 0);
}

#[test]
fn both_directions_cover_the_same_range() {
    let forward = Selection::new(2, 7);
    let backward = Selection::new(7, 2);
    assert_ne!(forward, backward); // the caret is elsewhere
    assert_eq!((forward.start(), forward.end()), (2, 7));
    assert_eq!(backward.range(), forward.range());
    assert_eq!(backward.len(), 5);
    assert!(!forward.is_backward());
    assert!(backward.is_backward());
    assert!(!forward.is_cursor() && !backward.is_cursor());
}

// ---- mapping through a patch ----

/// `selection` mapped through the patch of `edits` on `doc`.
fn mapped(doc: &str, selection: Selection, edits: &[(std::ops::Range<usize>, &'static str)]) -> Option<Selection> {
    let edits = edits.iter().map(|(range, text)| Edit::new(range.clone(), *text));
    selection.map(&Patch::from_edits(doc, edits).unwrap())
}

const DOC: &str = "hello world";
/// "he[llo] world"
const LLO: Selection = Selection { anchor: 2, head: 5, goal: None };

#[test]
fn a_cursor_moves_past_text_typed_at_it() {
    assert_eq!(mapped(DOC, Selection::cursor(5), &[(5..5, "!!")]), Some(Selection::cursor(7)));
}

#[test]
fn text_inserted_at_an_edge_stays_outside() {
    assert_eq!(mapped(DOC, LLO, &[(2..2, "X")]), Some(Selection::new(3, 6))); // heX[llo]
    assert_eq!(mapped(DOC, LLO, &[(5..5, "X")]), Some(Selection::new(2, 5))); // he[llo]X
}

#[test]
fn text_inserted_inside_makes_it_longer() {
    assert_eq!(mapped(DOC, LLO, &[(3..3, "X")]), Some(Selection::new(2, 6))); // he[lXlo]
}

#[test]
fn edits_before_shift_it_and_edits_after_leave_it() {
    assert_eq!(mapped(DOC, LLO, &[(0..1, "HH")]), Some(Selection::new(3, 6)));
    assert_eq!(mapped(DOC, LLO, &[(6..11, "")]), Some(LLO));
}

#[test]
fn typing_over_it_leaves_a_cursor_after_the_text() {
    // Retain(2) Insert("xy") Delete(3): both ends land after "xy".
    assert_eq!(mapped(DOC, LLO, &[(2..5, "xy")]), Some(Selection::cursor(4)));
}

#[test]
fn a_deleted_selection_becomes_a_cursor() {
    assert_eq!(mapped(DOC, LLO, &[(1..7, "")]), Some(Selection::cursor(1)));
}

#[test]
fn a_partly_deleted_selection_keeps_the_rest() {
    // Deleting "ell": the start is gone and moves to where the cut was.
    assert_eq!(mapped(DOC, LLO, &[(1..4, "")]), Some(Selection::new(1, 2))); // h[o] world
}

#[test]
fn the_direction_is_kept() {
    let backward = Selection::new(5, 2);
    assert_eq!(mapped(DOC, backward, &[(0..0, "X")]), Some(Selection::new(6, 3)));
    assert_eq!(mapped(DOC, backward, &[(2..2, "X")]), Some(Selection::new(6, 3)));
}

#[test]
fn a_selection_past_the_document_does_not_map() {
    assert_eq!(mapped(DOC, Selection::new(2, 12), &[]), None);
    assert_eq!(mapped(DOC, Selection::cursor(12), &[]), None);
    assert_eq!(mapped(DOC, Selection::cursor(11), &[]), Some(Selection::cursor(11)));
}

/// A random document and a selection on its char boundaries.
fn doc_and_selection() -> impl Strategy<Value = (String, Selection)> {
    (text(20), any::<Index>(), any::<Index>()).prop_map(|(doc, a, h)| {
        let boundaries = char_boundaries(&doc);
        let selection = Selection::new(*a.get(&boundaries), *h.get(&boundaries));
        (doc, selection)
    })
}

proptest! {
    #[test]
    fn the_ends_describe_the_range(anchor in 0..1000usize, head in 0..1000usize) {
        let selection = Selection::new(anchor, head);
        prop_assert!(selection.start() <= selection.end());
        prop_assert_eq!(selection.range().len(), selection.len());
        prop_assert!(selection.range().contains(&anchor) || anchor == selection.end());
        prop_assert!(selection.range().contains(&head) || head == selection.end());
        prop_assert_eq!(selection.is_cursor(), selection.len() == 0);
        // Swapping the ends changes only the direction.
        let swapped = Selection::new(head, anchor);
        prop_assert_eq!(swapped.range(), selection.range());
        prop_assert_eq!(swapped.is_backward(), !selection.is_backward() && !selection.is_cursor());
    }

    #[test]
    fn mapped_selections_fit_the_new_document(
        (doc, selection) in doc_and_selection(),
        raw in raw_edits(),
    ) {
        let patch = Patch::from_edits(doc.as_str(), make_edits(&doc, raw)).unwrap();
        let new = selection.map(&patch).expect("the selection fits the old document");
        prop_assert!(new.end() <= patch.len_after());
        // Direction kept, unless it collapsed to a cursor.
        prop_assert!(new.is_cursor() || new.is_backward() == selection.is_backward());
        // Mapping forgets the goal.
        prop_assert_eq!(selection.with_goal(7).map(&patch), Some(new));
        // Past the old document there is nothing to map.
        let beyond = Selection::new(selection.anchor, doc.len() + 1);
        prop_assert_eq!(beyond.map(&patch), None);
    }

    /// Edits that don't reach inside the selection (they may touch its
    /// edges, inserts right at them included) leave it covering exactly
    /// the same text.
    #[test]
    fn edits_outside_keep_the_selected_text(
        (doc, selection) in doc_and_selection(),
        before in raw_edits(),
        after in raw_edits(),
    ) {
        let (start, end) = (selection.start(), selection.end());
        let mut edits = make_edits(&doc[..start], before);
        edits.extend(make_edits(&doc[end..], after).into_iter().map(|edit| {
            Edit::new(edit.range.start + end..edit.range.end + end, edit.text)
        }));
        let patch = Patch::from_edits(doc.as_str(), edits).unwrap();
        let new_doc = patch.apply(&doc).unwrap();
        let new = selection.map(&patch).unwrap();
        prop_assert_eq!(&new_doc[new.range()], &doc[selection.range()]);
        prop_assert_eq!(new.is_backward(), selection.is_backward());
    }
}

// ---- SelectionSet ----

/// `SelectionSet::new` with the first selection as the primary.
fn set(selections: &[Selection]) -> SelectionSet {
    SelectionSet::new(selections[0], selections[1..].iter().copied())
}

fn cursor(pos: usize) -> Selection {
    Selection::cursor(pos)
}

fn sel(anchor: usize, head: usize) -> Selection {
    Selection::new(anchor, head)
}

#[test]
fn a_single_selection() {
    let single = SelectionSet::single(sel(2, 5));
    assert_eq!(single.as_slice(), [sel(2, 5)]);
    assert_eq!((single.primary(), single.primary_index(), single.len()), (sel(2, 5), 0, 1));
    assert_eq!(set(&[sel(2, 5)]), single);
}

#[test]
fn selections_are_sorted_and_the_primary_follows() {
    let set = set(&[cursor(9), cursor(1), sel(5, 3)]);
    assert_eq!(set.as_slice(), [cursor(1), sel(5, 3), cursor(9)]);
    assert_eq!((set.primary(), set.primary_index()), (cursor(9), 2));
}

#[test]
fn cursors_at_the_same_place_merge() {
    assert_eq!(set(&[cursor(2), cursor(2)]).as_slice(), [cursor(2)]);
}

#[test]
fn overlapping_selections_merge_into_their_union() {
    assert_eq!(set(&[sel(2, 7), sel(4, 9)]).as_slice(), [sel(2, 9)]);
    assert_eq!(set(&[sel(2, 9), sel(4, 5)]).as_slice(), [sel(2, 9)]); // contained
}

#[test]
fn a_cursor_inside_or_at_an_edge_disappears() {
    assert_eq!(set(&[sel(2, 5), cursor(4)]).as_slice(), [sel(2, 5)]);
    assert_eq!(set(&[sel(2, 5), cursor(5)]).as_slice(), [sel(2, 5)]);
    assert_eq!(set(&[sel(5, 2), cursor(2)]).as_slice(), [sel(5, 2)]); // keeps its direction
}

#[test]
fn touching_selections_stay_apart() {
    assert_eq!(set(&[sel(2, 5), sel(5, 8)]).as_slice(), [sel(2, 5), sel(5, 8)]);
}

#[test]
fn merges_chain() {
    // 2..4 overlaps 3..6, and the result overlaps 5..8.
    assert_eq!(set(&[sel(5, 8), sel(2, 4), sel(3, 6)]).as_slice(), [sel(2, 8)]);
}

#[test]
fn a_merge_keeps_the_primary() {
    let merged = set(&[cursor(4), sel(2, 5), cursor(9)]);
    assert_eq!(merged.as_slice(), [sel(2, 5), cursor(9)]);
    assert_eq!(merged.primary(), sel(2, 5)); // the primary cursor merged into it
}

#[test]
fn a_merged_selection_points_like_the_first_one() {
    assert_eq!(set(&[sel(7, 2), sel(4, 9)]).as_slice(), [sel(9, 2)]);
    assert_eq!(set(&[sel(2, 7), sel(9, 4)]).as_slice(), [sel(2, 9)]);
}

#[test]
fn transform_changes_every_selection_and_merges_again() {
    // Every cursor one to the right; 1 and 2 had been apart, 2 and 3 meet.
    let cursors = set(&[cursor(3), cursor(1), cursor(2)]);
    let moved = cursors.transform(|s| Selection::cursor((s.head + 1).min(3)));
    assert_eq!(moved.as_slice(), [cursor(2), cursor(3)]);
    assert_eq!(moved.primary(), cursor(3)); // cursor(3) stayed, merged with the one from 2
}

// ---- the goal column ----

#[test]
fn a_new_selection_has_no_goal() {
    assert_eq!(Selection::new(2, 5).goal, None);
    assert_eq!(Selection::cursor(5).goal, None);
    let aiming = Selection::cursor(5).with_goal(11);
    assert_eq!((aiming.head, aiming.goal), (5, Some(11)));
    assert_ne!(aiming, Selection::cursor(5)); // it moves differently
}

#[test]
fn an_edit_forgets_the_goal() {
    let aiming = Selection::cursor(5).with_goal(11);
    assert_eq!(mapped(DOC, aiming, &[(0..0, "X")]), Some(Selection::cursor(6)));
    assert_eq!(mapped(DOC, aiming, &[]), Some(Selection::cursor(5))); // even an empty one
    let set = SelectionSet::new(aiming, [Selection::new(7, 9).with_goal(3)]);
    let patch = Patch::from_edits(DOC, [Edit::new(0..0, "X")]).unwrap();
    assert!(set.map(&patch).unwrap().iter().all(|s| s.goal.is_none()));
}

#[test]
fn a_merge_forgets_the_goal_and_the_others_keep_theirs() {
    let set = SelectionSet::new(
        Selection::cursor(4).with_goal(10),
        [Selection::cursor(4).with_goal(2), Selection::cursor(8).with_goal(7)],
    );
    assert_eq!(set.as_slice(), [Selection::cursor(4), Selection::cursor(8).with_goal(7)]);
}

#[test]
fn transform_keeps_what_the_function_gives() {
    let set = SelectionSet::new(Selection::cursor(1).with_goal(5), [Selection::cursor(3)]);
    assert_eq!(set.transform(|s| s), set);
}

// ---- mapping a SelectionSet ----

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

/// A random document and selections on its char boundaries, the first
/// one primary.
fn doc_and_selections() -> impl Strategy<Value = (String, Vec<Selection>)> {
    (text(20), prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..8)).prop_map(
        |(doc, picks)| {
            let boundaries = char_boundaries(&doc);
            let selections = picks
                .iter()
                .map(|(a, h, is_cursor)| {
                    let anchor = *a.get(&boundaries);
                    let head = if *is_cursor { anchor } else { *h.get(&boundaries) };
                    Selection::new(anchor, head)
                })
                .collect();
            (doc, selections)
        },
    )
}

// ---- typing at a SelectionSet ----

#[test]
fn edits_replace_every_selection() {
    // "ab|cd [ef]"
    let set = set(&[cursor(2), sel(7, 5)]);
    let edits: Vec<Edit<'_>> = set.edits("!").collect();
    assert_eq!(edits, [Edit::new(2..2, "!"), Edit::new(5..7, "!")]);
    let patch = Patch::from_edits("abcd ef", edits).unwrap();
    assert_eq!(patch.apply("abcd ef").unwrap(), "ab!cd !");
}

/// One keystroke the way the document layer will do it: the set's
/// edits become a patch, the text applies it, the set maps through it.
fn type_text(tree: &mut PieceTree, set: &SelectionSet, text: &str) -> SelectionSet {
    let patch = Patch::from_edits(&*tree, set.edits(text)).unwrap();
    tree.apply(&patch).unwrap();
    set.map(&patch).unwrap()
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

    /// The whole loop on a tree: typing replaces every selection, and
    /// leaves only cursors, each right after a copy of what was typed.
    #[test]
    fn typing_leaves_a_cursor_after_every_copy(
        (doc, input) in doc_and_selections(),
        typed in text(3),
    ) {
        let mut tree = PieceTree::from_str(&doc);
        let set = set(&input);
        let expected = Patch::from_edits(doc.as_str(), set.edits(&typed)).unwrap().apply(&doc).unwrap();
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
