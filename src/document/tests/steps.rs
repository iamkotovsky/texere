//! Undo steps, the saved text and the history limit.

use super::*;

/// Type `text` one char at a time, the first a new step and the rest
/// joined to it: an insert session.
fn type_chars(doc: &mut TestDoc, text: &str) {
    for (i, c) in text.chars().enumerate() {
        let step = if i == 0 { Step::New } else { Step::Join };
        doc.run(insert(c.encode_utf8(&mut [0; 4])).step(step));
    }
}

/// The texts undo goes through, from now back to the first version.
fn undo_all(doc: &mut TestDoc) -> Vec<String> {
    let mut texts = vec![doc.text().to_string()];
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    texts
}

#[test]
fn every_edit_is_a_step_unless_it_joins() {
    let mut doc = TestDoc::new();
    type_text(&mut doc, "a");
    type_text(&mut doc, "b");
    type_chars(&mut doc, "cd");
    assert_eq!(undo_all(&mut doc), ["abcd", "ab", "a", ""]);
}

#[test]
fn joined_backspaces_are_one_step() {
    let mut doc = doc_with("hello", &[cursor(5)]);
    let backspace = go(Left).extend().when(is_cursor).then(delete());
    doc.run(backspace);
    for _ in 0..2 {
        doc.run(backspace.step(Step::Join));
    }
    assert_eq!(doc.text().to_string(), "he");
    doc.undo();
    assert_eq!((doc.text().to_string(), regions(&doc)), ("hello".into(), vec![cursor(5)]));
}

#[test]
fn moving_the_cursor_starts_a_new_step() {
    let mut doc = doc_with("ab", &[cursor(2)]);
    type_text(&mut doc, "x");
    doc.set_regions(Regions::single(cursor(0))); // a click
    doc.run(insert("y").step(Step::Join));
    doc.undo();
    assert_eq!(doc.text().to_string(), "abx");
}

#[test]
fn undo_closes_the_step() {
    let mut doc = TestDoc::new();
    type_text(&mut doc, "a");
    type_text(&mut doc, "b");
    doc.undo();
    doc.run(insert("c").step(Step::Join)); // after undo: a new step
    assert_eq!(undo_all(&mut doc), ["ac", "a", ""]);
    // Redo leaves the cursors where the step ended: a join continues it.
    // (An editor that wants a new step after redo doesn't ask to join.)
    type_text(&mut doc, "x");
    doc.undo();
    doc.redo();
    doc.run(insert("y").step(Step::Join));
    assert_eq!(undo_all(&mut doc), ["xy", ""]);
}

#[test]
fn saving_marks_the_text_unmodified_and_undo_comes_back_to_it() {
    let mut doc = TestDoc::from_str("ab");
    assert!(!doc.is_modified()); // just opened
    move_text_end(&mut doc, false);
    type_chars(&mut doc, "cd");
    assert!(doc.is_modified());
    doc.mark_saved();
    assert!(!doc.is_modified());
    doc.run(insert("ef").step(Step::Join)); // a new step after a save
    assert!(doc.is_modified());
    doc.undo();
    assert_eq!(doc.text().to_string(), "abcd");
    assert!(!doc.is_modified());
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
    assert!(doc.is_modified()); // the opened text, but not the saved one
}

#[test]
fn a_small_history_limit_keeps_the_newest_steps() {
    let mut doc = TestDoc::new();
    doc.set_history_limit(0);
    for word in ["one", " two", " three"] {
        type_chars(&mut doc, word);
    }
    assert_eq!(undo_all(&mut doc), ["one two three", "one two"]);
}

#[test]
fn compacting_changes_nothing_but_the_storage() {
    let mut doc = TestDoc::from_str("ab");
    doc.add_cursor(1);
    type_text(&mut doc, "xy");
    let (text, version, regions) = (doc.text().to_string(), doc.version(), doc.regions().clone());
    doc.compact();
    assert_eq!((doc.text().to_string(), doc.version(), doc.regions()), (text, version, &regions));
    doc.undo().unwrap();
    assert_eq!(doc.text().to_string(), "ab");
    doc.redo().unwrap();
    assert_eq!(doc.text().to_string(), "xyaxyb");
}
