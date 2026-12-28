use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::command::prelude::*;
use crate::selection::Selection;

mod chars;
mod edit;
mod home_end;
mod lines;
mod props;
mod selections;
mod steps;

fn cursor(pos: usize) -> Selection {
    Selection::cursor(pos)
}

/// A document holding `text` with these selections, the first primary.
fn doc_with(text: &str, selections: &[Selection]) -> Document {
    let mut doc = Document::from_str(text);
    doc.set_selections(SelectionSet::new(selections[0], selections[1..].iter().copied()));
    doc
}

fn selections(doc: &Document) -> Vec<Selection> {
    doc.selections().iter().copied().collect()
}

// The keys of a CUA editor, made of commands as a keymap would make
// them: the document has no arrow keys or Backspace of its own.

/// Type (or paste) `text` at every selection: a new undo step.
fn type_text(doc: &mut Document, text: &str) -> Option<Patch> {
    doc.run(insert(text))
}

/// Backspace: a cursor takes the char before it, then everything selected goes.
fn delete_backward(doc: &mut Document) -> Option<Patch> {
    doc.run(go(Left).extend().when(is_cursor).then(delete()))
}

/// The Delete key: as Backspace, the char after a cursor.
fn delete_forward(doc: &mut Document) -> Option<Patch> {
    doc.run(go(Right).extend().when(is_cursor).then(delete()))
}

/// ← (shift+← with `extend`): a selection collapses to its start.
fn move_left(doc: &mut Document, extend: bool) {
    if extend {
        doc.run(go(Left).extend());
    } else {
        doc.run(go(Left).when(is_cursor).otherwise(collapse(Start)));
    }
}

/// → (shift+→): a selection collapses to its end.
fn move_right(doc: &mut Document, extend: bool) {
    if extend {
        doc.run(go(Right).extend());
    } else {
        doc.run(go(Right).when(is_cursor).otherwise(collapse(End)));
    }
}

/// ↑ (shift+↑): a selection collapses to its start and moves from there;
/// on the first line, to the start of the text (the goal is lost there:
/// every action forgets it).
fn move_up(doc: &mut Document, extend: bool) {
    if extend {
        doc.run(go(Up).extend().fallback(go(TextStart).extend()));
    } else {
        doc.run(collapse(Start).when(is_selection).then(go(Up).fallback(go(TextStart))));
    }
}

/// ↓ (shift+↓): a selection collapses to its end and moves from there;
/// on the last line, to the end of the text.
fn move_down(doc: &mut Document, extend: bool) {
    if extend {
        doc.run(go(Down).extend().fallback(go(TextEnd).extend()));
    } else {
        doc.run(collapse(End).when(is_selection).then(go(Down).fallback(go(TextEnd))));
    }
}

/// Home (shift+Home).
fn move_line_start(doc: &mut Document, extend: bool) {
    if extend { doc.run(go(LineStart).extend()) } else { doc.run(go(LineStart)) };
}

/// End (shift+End).
fn move_line_end(doc: &mut Document, extend: bool) {
    if extend { doc.run(go(LineEnd).extend()) } else { doc.run(go(LineEnd)) };
}

/// ctrl+Home (shift+ctrl+Home).
fn move_text_start(doc: &mut Document, extend: bool) {
    if extend { doc.run(go(TextStart).extend()) } else { doc.run(go(TextStart)) };
}

/// ctrl+End (shift+ctrl+End).
fn move_text_end(doc: &mut Document, extend: bool) {
    if extend { doc.run(go(TextEnd).extend()) } else { doc.run(go(TextEnd)) };
}

/// Text with many lines: newlines, a few ASCII letters, and any char
/// now and then (multi-byte ones included). `text()` alone almost never
/// makes a `\n`.
fn lines_text(max: usize) -> impl Strategy<Value = String> {
    let c = prop_oneof![2 => Just('\n'), 3 => prop::char::range('a', 'c'), 1 => any::<char>()];
    prop::collection::vec(c, 0..=max).prop_map(String::from_iter)
}
