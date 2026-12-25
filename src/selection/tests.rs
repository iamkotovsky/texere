use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::change::Edit;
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
const LLO: Selection = Selection { anchor: 2, head: 5 };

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
