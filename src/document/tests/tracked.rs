//! Tracking selections: checked once, caught up through the change log.

use super::log::{action, perform};
use super::*;
use crate::text::PositionError;

fn many(regions: &[Region]) -> Regions {
    Regions::from_regions(regions[0], regions[1..].iter().copied())
}

/// A selection of one region.
fn single(region: Region) -> Regions {
    Regions::single(region)
}

#[test]
fn two_tracked_selections_fall_behind_and_catch_up() {
    let mut doc = TestDoc::from_str("hello world");
    let mut caret = doc.cursor(5).unwrap();
    let mut view = doc.selection(many(&[Region::new(0, 5), cursor(11)])).unwrap();
    type_text(&mut doc, "> "); // the document's own cursor, at 0
    assert_eq!(doc.current(&mut caret), Ok(&single(cursor(7))));
    delete_backward(&mut doc); // view never looked in between
    delete_backward(&mut doc);
    assert_eq!(doc.text().to_string(), "hello world");
    assert_eq!(doc.current(&mut view), Ok(&many(&[Region::new(0, 5), cursor(11)])));
    assert_eq!(doc.current(&mut caret), Ok(&single(cursor(5))));
}

#[test]
fn a_selection_is_checked_once_when_tracked() {
    let doc = TestDoc::from_str("é!");
    assert_eq!(doc.cursor(1).err(), Some(PositionError::NotCharBoundary(1)));
    assert_eq!(doc.select(4, 0).err(), Some(PositionError::OutOfBounds { offset: 4, len: 3 }));
    assert_eq!(doc.selection(many(&[cursor(0), Region::new(2, 1)])).err(), Some(PositionError::NotCharBoundary(1)));
    assert!(doc.selection(many(&[cursor(0), Region::new(3, 2)])).is_ok());
}

#[test]
fn a_selection_behind_the_log_is_too_old_and_left_as_it_was() {
    let mut doc = TestDoc::from_str("ab");
    doc.set_change_log_limit(0);
    let mut stale = doc.cursor(2).unwrap();
    type_text(&mut doc, "x");
    let mut one_behind = doc.cursor(0).unwrap();
    type_text(&mut doc, "y");
    let before = format!("{stale:?}");
    assert_eq!(doc.current(&mut stale), Err(LogError::TooOld));
    assert_eq!(format!("{stale:?}"), before);
    assert_eq!(doc.current(&mut one_behind), Ok(&single(cursor(0))));
}

#[test]
fn a_selection_of_another_document_is_refused() {
    let one = TestDoc::from_str("same");
    let other = TestDoc::from_str("same");
    let mut caret = one.cursor(4).unwrap();
    assert_eq!(other.current(&mut caret), Err(LogError::OtherDocument));
}

#[test]
fn two_views_edit_one_document() {
    let mut doc = Document::from_str("ab\ncd");
    let mut left = doc.cursor(0).unwrap();
    let mut right = doc.cursor(5).unwrap();
    assert_eq!(doc.run(&mut left, insert("> ")), Ok(true));
    assert_eq!(doc.last_patch().unwrap().apply("ab\ncd").unwrap(), "> ab\ncd");
    assert_eq!(doc.run(&mut right, insert("!")), Ok(true)); // caught up first: 5 → 7
    assert_eq!(doc.text().to_string(), "> ab\ncd!");
    assert_eq!(doc.current(&mut left), Ok(&single(cursor(2))));
    assert_eq!(doc.current(&mut right).unwrap().primary(), cursor(8));
    assert_eq!(doc.run(&mut left, go(Right)), Ok(false)); // a motion: no patch, the same version
}

#[test]
fn undo_is_the_documents_and_moves_the_view_it_is_given() {
    let mut doc = Document::from_str("ab");
    let mut one = doc.cursor(0).unwrap();
    let mut other = doc.cursor(2).unwrap();
    doc.run(&mut one, insert("x")).unwrap();
    doc.run(&mut other, insert("y")).unwrap(); // a separate step: it starts elsewhere
    assert_eq!(doc.undo(&mut one), Ok(true)); // takes back other's step
    assert_eq!(doc.text().to_string(), "xab");
    assert_eq!(doc.current(&mut one), Ok(&single(cursor(3)))); // where that step began
    assert_eq!(doc.current(&mut other), Ok(&single(cursor(3))));
    assert_eq!(doc.undo(&mut one), Ok(true));
    assert_eq!(doc.undo(&mut one), Ok(false));
    assert_eq!(doc.redo(&mut other), Ok(true));
    assert_eq!(doc.current(&mut other), Ok(&single(cursor(1))));
}

#[test]
fn run_on_a_selection_it_cant_use_changes_nothing() {
    let mut doc = Document::from_str("ab");
    doc.set_change_log_limit(0);
    let mut stale = doc.cursor(0).unwrap();
    let mut caret = doc.cursor(2).unwrap();
    doc.run(&mut caret, insert("x")).unwrap();
    doc.run(&mut caret, insert("y")).unwrap();
    let version = doc.version();
    assert_eq!(doc.run(&mut stale, insert("z")), Err(LogError::TooOld));
    let mut foreign = Document::from_str("ab").cursor(0).unwrap();
    assert_eq!(doc.run(&mut foreign, insert("z")), Err(LogError::OtherDocument));
    assert_eq!(doc.undo(&mut foreign), Err(LogError::OtherDocument));
    assert_eq!((doc.text().to_string(), doc.version()), ("abxy".into(), version));
    assert_eq!(doc.undo(&mut stale), Ok(true)); // replaced, not caught up: never too old
    assert_eq!(doc.current(&mut stale), Ok(&single(cursor(3))));
}

#[test]
fn snap_makes_positions_from_outside_valid_and_keeps_goals() {
    let doc = Document::from_str("é!");
    let goal = Region { goal: Some(7), ..Region::new(1, 9) };
    assert_eq!(doc.snap(single(goal)), single(Region { goal: Some(7), ..Region::new(0, 3) }));
    assert_eq!(doc.snap(many(&[cursor(9), cursor(1), cursor(3)])), many(&[cursor(3), cursor(0)]));
}

proptest! {
    /// Caught up only at the end, a selection lands where it would
    /// had it been caught up after every change, and it still fits the
    /// text.
    #[test]
    fn catching_up_late_is_catching_up_on_every_change(
        start in lines_text(12),
        spots in prop::collection::vec(any::<Index>(), 1..5),
        actions in prop::collection::vec(action(), 0..24),
    ) {
        let mut doc = TestDoc::from_str(&start);
        let cursors: Vec<Region> = spots.iter().map(|i| cursor(doc.text().clip(i.index(start.len() + 1), Bias::Left))).collect();
        let mut eager = doc.selection(many(&cursors)).unwrap();
        let mut late = eager.clone();
        for a in &actions {
            perform(&mut doc, a);
            doc.current(&mut eager).unwrap();
        }
        let late = doc.current(&mut late).unwrap().clone();
        prop_assert_eq!(&late, doc.current(&mut eager).unwrap());
        prop_assert!(doc.selection(late).is_ok());
    }
}

#[test]
fn constructors_check_and_near_ones_snap() {
    let doc = Document::from_str("é!");
    let mut range = doc.select(3, 0).unwrap(); // backward: head before anchor
    assert_eq!(doc.current(&mut range).unwrap().primary(), Region::new(3, 0));
    assert_eq!(doc.select(0, 1).err(), Some(PositionError::NotCharBoundary(1)));
    assert_eq!(doc.cursor(9).err(), Some(PositionError::OutOfBounds { offset: 9, len: 3 }));
    let mut click = doc.cursor_near(1); // inside é: its start
    assert_eq!(doc.current(&mut click), Ok(&Regions::cursor(0)));
    let mut saved = doc.selection_near(many(&[cursor(9), cursor(1)]));
    assert_eq!(doc.current(&mut saved), Ok(&many(&[cursor(3), cursor(0)])));
}
