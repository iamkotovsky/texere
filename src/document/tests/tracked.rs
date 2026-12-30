//! Tracked values: checked once, caught up through the change log.

use super::log::{action, perform};
use super::*;
use crate::text::PositionError;

fn set(selections: &[Selection]) -> SelectionSet {
    SelectionSet::new(selections[0], selections[1..].iter().copied())
}

#[test]
fn two_tracked_values_fall_behind_and_catch_up() {
    let mut doc = Document::from_str("hello world");
    let mut caret = doc.track(cursor(5)).unwrap();
    let mut view = doc.track(set(&[Selection::new(0, 5), cursor(11)])).unwrap();
    type_text(&mut doc, "> "); // the document's own cursor, at 0
    assert_eq!(doc.current(&mut caret), Ok(&cursor(7)));
    delete_backward(&mut doc); // view never looked in between
    delete_backward(&mut doc);
    assert_eq!(doc.text().to_string(), "hello world");
    assert_eq!(doc.current(&mut view), Ok(&set(&[Selection::new(0, 5), cursor(11)])));
    assert_eq!(doc.current(&mut caret), Ok(&cursor(5)));
}

#[test]
fn a_value_is_checked_once_when_tracked() {
    let doc = Document::from_str("é!");
    assert_eq!(doc.track(cursor(1)).err(), Some(PositionError::NotCharBoundary(1)));
    assert_eq!(doc.track(Selection::new(4, 0)).err(), Some(PositionError::OutOfBounds { offset: 4, len: 3 }));
    assert_eq!(doc.track(set(&[cursor(0), Selection::new(2, 1)])).err(), Some(PositionError::NotCharBoundary(1)));
    assert!(doc.track(set(&[cursor(0), Selection::new(3, 2)])).is_ok());
}

#[test]
fn a_value_behind_the_log_is_too_old_and_left_as_it_was() {
    let mut doc = Document::from_str("ab");
    doc.set_change_log_limit(0);
    let mut stale = doc.track(cursor(2)).unwrap();
    type_text(&mut doc, "x");
    let mut one_behind = doc.track(cursor(0)).unwrap();
    type_text(&mut doc, "y");
    let before = format!("{stale:?}");
    assert_eq!(doc.current(&mut stale), Err(LogError::TooOld));
    assert_eq!(format!("{stale:?}"), before);
    assert_eq!(doc.current(&mut one_behind), Ok(&cursor(0)));
}

#[test]
fn a_value_of_another_document_is_refused() {
    let one = Document::from_str("same");
    let other = Document::from_str("same");
    let mut caret = one.track(cursor(4)).unwrap();
    assert_eq!(other.current(&mut caret), Err(LogError::OtherDocument));
}

proptest! {
    /// Caught up only at the end, a tracked set lands where it would
    /// had it been caught up after every change, and it still fits the
    /// text.
    #[test]
    fn catching_up_late_is_catching_up_on_every_change(
        start in lines_text(12),
        spots in prop::collection::vec(any::<Index>(), 1..5),
        actions in prop::collection::vec(action(), 0..24),
    ) {
        let mut doc = Document::from_str(&start);
        let cursors: Vec<Selection> = spots.iter().map(|i| cursor(doc.text().clip(i.index(start.len() + 1), Bias::Left))).collect();
        let mut eager = doc.track(set(&cursors)).unwrap();
        let mut late = eager.clone();
        for a in &actions {
            perform(&mut doc, a);
            doc.current(&mut eager).unwrap();
        }
        let late = doc.current(&mut late).unwrap().clone();
        prop_assert_eq!(&late, doc.current(&mut eager).unwrap());
        prop_assert!(doc.track(late).is_ok());
    }
}
