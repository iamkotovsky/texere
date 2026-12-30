//! Typing and deleting at every cursor.

use super::*;

#[test]
fn a_new_document_is_empty_with_a_cursor_at_0() {
    let doc = Document::new();
    assert_eq!(doc.text().to_string(), "");
    assert_eq!(selections(&doc), [cursor(0)]);
    assert!(!doc.history().can_undo());
}

#[test]
fn typing_at_two_cursors() {
    let mut doc = doc_with("ab cd", &[cursor(2), cursor(5)]);
    type_text(&mut doc, "!");
    type_text(&mut doc, "?");
    assert_eq!(doc.text().to_string(), "ab!? cd!?");
    assert_eq!(selections(&doc), [cursor(4), cursor(9)]);
}

#[test]
fn typing_replaces_a_selection() {
    let mut doc = doc_with("hello world", &[Selection::new(11, 6)]);
    let patch = type_text(&mut doc, "there").unwrap();
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(selections(&doc), [cursor(11)]);
    assert_eq!(patch.apply("hello world").unwrap(), "hello there"); // for others to follow
}

#[test]
fn undo_and_redo_restore_text_and_selections() {
    let mut doc = doc_with("hello world", &[Selection::new(6, 11)]);
    type_text(&mut doc, "there");
    type_text(&mut doc, "!");

    let undone = doc.undo().cloned().unwrap();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there".into(), vec![cursor(11)]));
    assert_eq!(undone.apply("hello there!").unwrap(), "hello there");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![Selection::new(6, 11)]));
    assert_eq!(doc.undo(), None);

    let redone = doc.redo().cloned().unwrap();
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(redone.apply("hello world").unwrap(), "hello there");
    doc.redo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there!".into(), vec![cursor(12)]));
    assert_eq!(doc.redo(), None);
}

#[test]
fn typing_nothing_at_cursors_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(1)]);
    type_text(&mut doc, "");
    assert!(!doc.history().can_undo());
    // But typing nothing over a selection deletes it.
    let mut doc = doc_with("ab", &[Selection::new(0, 1)]);
    type_text(&mut doc, "");
    assert_eq!(doc.text().to_string(), "b");
    assert!(doc.history().can_undo());
}

#[test]
fn backspace_deletes_a_char_before_every_cursor_and_every_selection() {
    // "ab|c [de]f|"
    let mut doc = doc_with("abc def", &[cursor(2), Selection::new(4, 6), cursor(7)]);
    delete_backward(&mut doc);
    assert_eq!(doc.text().to_string(), "ac ");
    assert_eq!(selections(&doc), [cursor(1), cursor(3)]);
}

#[test]
fn delete_removes_a_char_after_every_cursor_and_every_selection() {
    // "|ab [cd]ef|": the cursor at the end has nothing after it.
    let mut doc = doc_with("ab cdef", &[cursor(0), Selection::new(3, 5), cursor(7)]);
    delete_forward(&mut doc);
    assert_eq!(doc.text().to_string(), "b ef");
    assert_eq!(selections(&doc), [cursor(0), cursor(2), cursor(4)]);
}

#[test]
fn a_char_is_deleted_whole() {
    // "aé🦀|": backspace removes the 4 bytes of 🦀, delete the 2 of é.
    let mut doc = doc_with("aé🦀", &[cursor(7)]);
    delete_backward(&mut doc);
    assert_eq!((doc.text().to_string(), selections(&doc)), ("aé".into(), vec![cursor(3)]));
    let mut doc = doc_with("aé🦀", &[cursor(1)]);
    delete_forward(&mut doc);
    assert_eq!(doc.text().to_string(), "a🦀");
}

#[test]
fn neighbouring_cursors_both_delete() {
    // "ab|c|d": the ranges 1..2 and 2..3 touch.
    let mut doc = doc_with("abcd", &[cursor(2), cursor(3)]);
    delete_backward(&mut doc);
    assert_eq!(doc.text().to_string(), "ad");
    assert_eq!(selections(&doc), [cursor(1)]); // they met and merged
}

#[test]
fn deleting_nothing_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(0)]);
    delete_backward(&mut doc);
    let mut at_end = doc_with("ab", &[cursor(2)]);
    delete_forward(&mut at_end);
    assert!(!doc.history().can_undo() && !at_end.history().can_undo());
    assert_eq!(doc.text().to_string(), "ab");
}

#[test]
fn undo_brings_deleted_text_back() {
    let mut doc = doc_with("hello world", &[cursor(5), cursor(11)]);
    delete_backward(&mut doc);
    assert_eq!(doc.text().to_string(), "hell worl");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![cursor(5), cursor(11)]));
}
