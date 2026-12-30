//! `then`: one command in two passes, one undo step.

use super::*;

/// The CUA Backspace from parts: a cursor takes the char before it, a
/// selection itself, and then it all goes.
fn backspace() -> impl Command {
    go(Left).extend().when(is_cursor).then(delete())
}

#[test]
fn then_runs_on_what_the_first_left() {
    // vim dw: select to the next word, then delete.
    let mut doc = doc_with("one two", &[0]);
    doc.run(go(Right).over(is_letter).over(' ').select().then(delete()));
    assert_eq!(doc.text().to_string(), "two");
    assert_eq!(heads(&doc), [0]);
}

#[test]
fn undo_goes_back_to_where_the_command_started() {
    let mut doc = doc_with("abc", &[2]);
    doc.run(backspace());
    assert_eq!(doc.text().to_string(), "ac");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
    // The cursor, not the char the command selected on the way.
    assert_eq!(doc.selections().iter().copied().collect::<Vec<_>>(), [Selection::cursor(2)]);
}

#[test]
fn redo_goes_to_where_the_command_ended() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("()").then(go(Left)));
    assert_eq!(heads(&doc), [1]);
    doc.undo();
    doc.redo();
    assert_eq!(doc.text().to_string(), "()");
    assert_eq!(heads(&doc), [1]); // between, not after `)`
}

#[test]
fn several_edits_are_one_step() {
    let mut doc = doc_with("ab", &[1]);
    let patch = doc.run(insert("(").then(go(Right)).then(insert(")"))).cloned().unwrap();
    assert_eq!(doc.text().to_string(), "a(b)");
    assert_eq!(patch.apply("ab").unwrap(), "a(b)");
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
    assert!(!doc.history().can_undo());
}

#[test]
fn two_motions_are_two_passes() {
    // 0..2 and 1..3 overlap and merge into 0..3 before the collapse,
    // which leaves one cursor. Applied to each selection on its own, the
    // collapse would leave two, at 0 and 1.
    let mut doc = doc_with("abcd", &[0, 1]);
    doc.run(go(Right).by(2).extend().then(collapse(Start)));
    assert_eq!(heads(&doc), [0]);
}
