//! `Step`: joining the last undo step.

use super::*;

/// Undo until nothing is left; the texts on the way, newest first.
fn undo_all(doc: &mut Document) -> Vec<String> {
    let mut texts = Vec::new();
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    texts
}

#[test]
fn every_command_is_a_new_step_by_default() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::New));
    doc.run(insert("c"));
    assert_eq!(undo_all(&mut doc), ["ab", "a", ""]);
}

#[test]
fn an_insert_session_joins_into_one_step() {
    let mut doc = doc_with("x", &[0, 1]);
    doc.run(insert("a"));
    for key in ["b", "c", "\n", "d"] {
        doc.run(insert(key).step(Step::Join));
    }
    assert_eq!(doc.text().to_string(), "abc\ndxabc\nd");
    assert_eq!(undo_all(&mut doc), ["x"]);
    doc.redo();
    assert_eq!(heads(&doc), [5, 11]);
}

#[test]
fn a_join_after_a_motion_in_the_same_command_still_joins() {
    // The auto-pair's step ends between the parens, where the next key
    // starts: the step's end was set after the motion.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("()").then(go(Left)));
    doc.run(insert("x").step(Step::Join));
    assert_eq!(doc.text().to_string(), "(x)");
    assert_eq!(undo_all(&mut doc), [""]);
}

#[test]
fn history_refuses_joins_that_make_no_sense() {
    // The cursor moved in between.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("ab"));
    doc.run(go(Left));
    doc.run(insert("x").step(Step::Join));
    assert_eq!(undo_all(&mut doc), ["ab", ""]);
    // After an undo.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::Join));
    doc.undo();
    doc.run(insert("c").step(Step::Join));
    assert_eq!(doc.text().to_string(), "c");
    assert_eq!(undo_all(&mut doc), [""]);
    // At the save point.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.mark_saved();
    doc.run(insert("b").step(Step::Join));
    doc.undo();
    assert!(!doc.is_modified()); // back to exactly what was saved
}

#[test]
fn the_outer_step_wins_and_motions_record_nothing() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::New).step(Step::Join));
    assert_eq!(undo_all(&mut doc), [""]);
    let mut doc = doc_with("ab", &[0]);
    doc.run(go(Right).step(Step::Join));
    assert!(!doc.history().can_undo());
}

#[test]
fn a_long_session_is_one_step() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    for _ in 0..10_000 {
        doc.run(insert("a").step(Step::Join));
    }
    assert_eq!(doc.text().len(), 10_001);
    assert_eq!(undo_all(&mut doc), [""]);
}
