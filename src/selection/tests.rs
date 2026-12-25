use proptest::prelude::*;

use super::*;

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
}
