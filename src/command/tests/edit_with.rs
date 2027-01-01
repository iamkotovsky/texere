//! `edit_with`: an edit computed for each region.

use std::borrow::Cow;
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::edit::{doc_with_regions, selection_on};
use super::*;

#[test]
fn the_closure_sees_each_region_in_order() {
    let mut doc = doc_with_regions("ab cd ef", &[Region::new(3, 5), Region::cursor(1), Region::new(8, 6)]);
    let seen = RefCell::new(Vec::new());
    let result = doc.run(edit_with(|s: &Site<'_>| -> Option<&'static str> {
        let borrowed = matches!(s.selected(), Cow::Borrowed(_));
        seen.borrow_mut().push((s.index, s.count, s.is_primary, s.region, s.selected().into_owned(), borrowed));
        None // leave every region alone
    }));
    assert_eq!(result, None); // nothing changed: no patch, no step
    assert!(!doc.history().can_undo());
    assert_eq!(seen.into_inner(), [
        (0, 3, false, Region::cursor(1), String::new(), true), // a cursor selects ""
        (1, 3, true, Region::new(3, 5), "cd".to_string(), true), // the primary
        (2, 3, false, Region::new(8, 6), "ef".to_string(), true), // backward
    ]);
}

#[test]
fn paste_gives_each_cursor_its_line_when_the_counts_match() {
    let paste = |clipboard: &'static str| {
        let lines: Vec<&'static str> = clipboard.lines().collect();
        edit_with(move |s: &Site<'_>| Some(if lines.len() == s.count { lines[s.index] } else { clipboard }))
    };
    let mut doc = doc_with("\n\n", &[0, 1, 2]);
    doc.run(paste("a\nb\nc"));
    assert_eq!(doc.text().to_string(), "a\nb\nc");
    assert_eq!(heads(&doc), [1, 3, 5]); // after what each got
    let mut doc = doc_with("\n", &[0, 1]);
    doc.run(paste("a\nb\nc")); // three lines, two cursors: all of it at each
    assert_eq!(doc.text().to_string(), "a\nb\nc\na\nb\nc");
}

#[test]
fn case_surround_and_numbering_from_the_region() {
    let mut doc = doc_with_regions("ab cd ef", &[Region::new(0, 2), Region::new(6, 8)]);
    doc.run(edit_with(|s: &Site<'_>| Some(s.selected().to_uppercase())));
    assert_eq!(doc.text().to_string(), "AB cd EF");
    let mut doc = doc_with_regions("ab cd", &[Region::new(0, 2), Region::new(3, 5)]);
    doc.run(edit_with(|s: &Site<'_>| Some(format!("({})", s.selected()))));
    assert_eq!(doc.text().to_string(), "(ab) (cd)");
    let mut doc = doc_with("a\nb\nc", &[0, 2, 4]);
    doc.run(edit_with(|s: &Site<'_>| Some(format!("{}. ", s.index + 1))));
    assert_eq!(doc.text().to_string(), "1. a\n2. b\n3. c");
}

#[test]
fn an_edit_with_is_one_undo_step() {
    let start = [Region::new(0, 2), Region::cursor(5), Region::new(8, 6)]; // "ab", a cursor, "ef" backward
    let mut doc = doc_with_regions("ab cd ef", &start);
    // `None` for the cursor: only the selections change.
    doc.run(edit_with(|s: &Site<'_>| (!s.region.is_cursor()).then(|| s.selected().repeat(2))));
    assert_eq!(doc.text().to_string(), "abab cd efef");
    let after = doc.regions().clone();
    assert!(doc.undo().is_some());
    assert_eq!(doc.text().to_string(), "ab cd ef");
    assert_eq!(regions_of(&doc), start);
    assert!(doc.redo().is_some());
    assert_eq!(doc.text().to_string(), "abab cd efef");
    assert_eq!(doc.regions(), &after);
}

#[test]
fn a_closure_that_panics_changes_nothing() {
    let mut doc = doc_with("abc", &[0, 1, 2]);
    let before = doc.regions().clone();
    let run = catch_unwind(AssertUnwindSafe(|| {
        doc.run(edit_with(|s: &Site<'_>| if s.index == 2 { panic!("the third region") } else { Some("x") }));
    }));
    assert!(run.is_err());
    // The first two edits were made, not applied: the closure runs
    // while the edits are collected, before anything changes.
    assert_eq!(doc.text().to_string(), "abc");
    assert_eq!(doc.regions(), &before);
    assert!(!doc.history().can_undo());
}

#[test]
fn a_boxed_edit_with_runs_by_reference() {
    let upper: Box<dyn Command> = Box::new(edit_with(|s: &Site<'_>| Some(s.selected().to_uppercase())));
    let mut doc = doc_with_regions("ab", &[Region::new(0, 2)]);
    doc.run(&*upper);
    assert_eq!(doc.text().to_string(), "AB");
    assert!(upper.edits());
}

proptest! {
    /// Each region's text replaced with what the closure returned for
    /// it (some regions left alone), as done by hand on a `String`; the
    /// patch takes the old text to the new, one undo brings back text
    /// and selection, redo the new ones.
    #[test]
    fn edit_with_agrees_with_a_string_model(
        start in text(12),
        seeds in prop::collection::vec((any::<Index>(), any::<Index>()), 1..5),
        skip in any::<usize>(),
    ) {
        let selection = selection_on(&start, &seeds);
        let new_text = |index: usize, old: &str| (index % 3 != skip % 3).then(|| format!("<{index}{old}>"));
        let mut doc = TestDoc::from_str(&start);
        doc.set_regions(selection.clone());
        let patch = doc.run(edit_with(|s: &Site<'_>| new_text(s.index, &s.selected()))).cloned();
        let mut want = start.clone();
        for (index, s) in selection.iter().enumerate().rev() {
            if let Some(new) = new_text(index, &start[s.range()]) {
                want.replace_range(s.range(), &new);
            }
        }
        prop_assert_eq!(doc.text().to_string(), want.clone());
        let changed = want != start;
        prop_assert_eq!(patch.is_some(), changed);
        if let Some(patch) = &patch {
            prop_assert_eq!(patch.apply(&start).unwrap(), want.clone());
        }
        let after = doc.regions().clone();
        if changed {
            doc.undo();
            prop_assert_eq!(doc.text().to_string(), start);
            prop_assert_eq!(doc.regions(), &selection);
            doc.redo();
            prop_assert_eq!(doc.text().to_string(), want);
            prop_assert_eq!(doc.regions(), &after);
        }
    }
}
