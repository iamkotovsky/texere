//! Undo and redo, merging steps, the saved text and the limit.

use super::*;

#[test]
fn an_empty_history_has_nothing_to_undo_or_redo() {
    let mut history = History::new();
    assert!(!history.can_undo() && !history.can_redo());
    assert_eq!(history.undo(), None);
    assert_eq!(history.redo(), None);
}

#[test]
fn undo_and_redo_walk_through_the_steps() {
    let mut editor = Editor::new("");
    editor.type_at(0, "ab");
    editor.type_at(2, "cd");

    assert!(editor.undo());
    assert_eq!((editor.text.as_str(), &editor.selection), ("ab", &cursor(2)));
    assert!(editor.undo());
    assert_eq!((editor.text.as_str(), &editor.selection), ("", &cursor(0)));
    assert!(!editor.undo()); // the start of history
    assert!(editor.history.can_redo());

    assert!(editor.redo());
    assert!(editor.redo());
    assert_eq!((editor.text.as_str(), &editor.selection), ("abcd", &cursor(4)));
    assert!(!editor.redo()); // nothing left to redo
}

#[test]
fn a_change_after_undo_drops_the_redo_steps() {
    let mut editor = Editor::new("");
    editor.type_at(0, "ab");
    editor.type_at(2, "cd");
    editor.undo();
    editor.type_at(2, "XY");
    assert!(!editor.history.can_redo());
    assert!(!editor.redo());
    editor.undo();
    editor.undo();
    assert_eq!(editor.text, "");
    editor.redo();
    editor.redo();
    assert_eq!(editor.text, "abXY"); // "cd" is gone for good
}

#[test]
fn typed_letters_become_one_step() {
    let mut editor = Editor::new("");
    assert!(!editor.type_merged("a")); // nothing to merge into yet
    assert!(editor.type_merged("b"));
    assert!(editor.type_merged("c"));
    assert_eq!(editor.text, "abc");
    assert!(editor.undo());
    assert_eq!((editor.text.as_str(), &editor.selection), ("", &cursor(0)));
    assert!(!editor.undo()); // it was one step
    assert!(editor.redo());
    assert_eq!((editor.text.as_str(), &editor.selection), ("abc", &cursor(3)));
}

#[test]
fn a_cursor_moved_elsewhere_starts_a_new_step() {
    let mut editor = Editor::new("");
    editor.type_merged("ab");
    editor.selection = cursor(0); // a click at the start
    assert!(!editor.type_merged("x"));
    assert_eq!(editor.text, "xab");
    editor.undo();
    assert_eq!((editor.text.as_str(), &editor.selection), ("ab", &cursor(0)));
}

#[test]
fn no_merging_into_a_step_that_can_be_redone() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    editor.type_at(1, "b");
    editor.undo(); // "a", cursor at 1: where step "a" left it
    assert!(!editor.type_merged("x")); // "b" could still be redone
    assert_eq!(editor.text, "ax");
    editor.undo();
    assert_eq!(editor.text, "a"); // "x" is its own step, "a" untouched
}

#[test]
fn undo_and_redo_come_back_to_the_saved_text() {
    let mut editor = Editor::new("");
    assert!(editor.history.is_saved()); // just opened
    editor.type_at(0, "a");
    assert!(!editor.history.is_saved());
    editor.history.mark_saved();
    editor.type_at(1, "b");
    assert!(!editor.history.is_saved());
    editor.undo(); // "a", as saved
    assert!(editor.history.is_saved());
    editor.undo(); // "", before the save
    assert!(!editor.history.is_saved());
    editor.redo();
    assert!(editor.history.is_saved());
}

#[test]
fn a_change_after_undoing_past_the_save_loses_it() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    editor.history.mark_saved();
    editor.undo();
    editor.type_at(0, "c"); // drops the step to "a"
    editor.undo();
    assert!(!editor.history.is_saved()); // "": not what was saved
    editor.redo();
    assert!(!editor.history.is_saved()); // "c": nor this
}

#[test]
fn no_merging_into_the_step_that_ends_in_the_saved_text() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    editor.history.mark_saved();
    assert!(!editor.type_merged("b")); // would change what "a" undoes to
    editor.undo();
    assert_eq!(editor.text, "a");
    assert!(editor.history.is_saved());
}

#[test]
fn past_the_limit_the_oldest_steps_are_dropped() {
    let mut editor = Editor::new("");
    editor.history.set_limit(0); // keeps only the newest step
    editor.type_at(0, "a");
    editor.type_at(1, "b");
    editor.type_at(2, "c");
    assert!(editor.undo());
    assert_eq!(editor.text, "ab");
    assert!(!editor.undo()); // "a" and "b" were dropped
    assert!(editor.redo());
    assert_eq!(editor.history.size(), editor.history.steps[0].size());
}

#[test]
fn lowering_the_limit_drops_steps_at_once() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    editor.type_at(1, "b");
    editor.type_merged("c"); // an open group on the newest step
    editor.history.set_limit(0); // no new change needed
    assert_eq!(editor.history.steps.len(), 1);
    assert_eq!(editor.history.size(), editor.history.steps[0].size() + editor.history.open.as_ref().map_or(0, |o| o.size));
    assert!(editor.undo()); // the newest step, with its group
    assert_eq!(editor.text, "a");
    assert!(!editor.undo());
}

#[test]
fn the_saved_text_goes_when_its_step_does() {
    let mut editor = Editor::new("");
    editor.history.set_limit(0);
    editor.type_at(0, "a");
    editor.history.mark_saved();
    editor.type_at(1, "b"); // drops the step to "a", not the text after it
    editor.undo();
    assert!(editor.history.is_saved()); // "a": still reachable
    editor.redo();
    editor.type_at(2, "c"); // now the step from "a" to "ab" goes too
    editor.undo();
    assert!(!editor.history.is_saved()); // "ab"
}
