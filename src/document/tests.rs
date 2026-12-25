use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::selection::Selection;
use crate::testing::{char_boundaries, text};

fn cursor(pos: usize) -> Selection {
    Selection::cursor(pos)
}

/// A document holding `text` with these selections, the first primary.
fn doc_with(text: &str, selections: &[Selection]) -> Document {
    let mut doc = Document::from_str(text);
    doc.selections = SelectionSet::new(selections[0], selections[1..].iter().copied());
    doc
}

fn selections(doc: &Document) -> Vec<Selection> {
    doc.selections().iter().copied().collect()
}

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
    doc.insert("!");
    doc.insert("?");
    assert_eq!(doc.text().to_string(), "ab!? cd!?");
    assert_eq!(selections(&doc), [cursor(4), cursor(9)]);
}

#[test]
fn typing_replaces_a_selection() {
    let mut doc = doc_with("hello world", &[Selection::new(11, 6)]);
    let patch = doc.insert("there");
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(selections(&doc), [cursor(11)]);
    assert_eq!(patch.apply("hello world").unwrap(), "hello there"); // for others to follow
}

#[test]
fn undo_and_redo_restore_text_and_selections() {
    let mut doc = doc_with("hello world", &[Selection::new(6, 11)]);
    doc.insert("there");
    doc.break_group(); // two steps
    doc.insert("!");

    let undone = doc.undo().unwrap();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there".into(), vec![cursor(11)]));
    assert_eq!(undone.apply("hello there!").unwrap(), "hello there");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![Selection::new(6, 11)]));
    assert_eq!(doc.undo(), None);

    let redone = doc.redo().unwrap();
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(redone.apply("hello world").unwrap(), "hello there");
    doc.redo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there!".into(), vec![cursor(12)]));
    assert_eq!(doc.redo(), None);
}

#[test]
fn typing_nothing_at_cursors_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(1)]);
    doc.insert("");
    assert!(!doc.history().can_undo());
    // But typing nothing over a selection deletes it.
    let mut doc = doc_with("ab", &[Selection::new(0, 1)]);
    doc.insert("");
    assert_eq!(doc.text().to_string(), "b");
    assert!(doc.history().can_undo());
}

#[test]
fn backspace_deletes_a_char_before_every_cursor_and_every_selection() {
    // "ab|c [de]f|"
    let mut doc = doc_with("abc def", &[cursor(2), Selection::new(4, 6), cursor(7)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "ac ");
    assert_eq!(selections(&doc), [cursor(1), cursor(3)]);
}

#[test]
fn delete_removes_a_char_after_every_cursor_and_every_selection() {
    // "|ab [cd]ef|": the cursor at the end has nothing after it.
    let mut doc = doc_with("ab cdef", &[cursor(0), Selection::new(3, 5), cursor(7)]);
    doc.delete_forward();
    assert_eq!(doc.text().to_string(), "b ef");
    assert_eq!(selections(&doc), [cursor(0), cursor(2), cursor(4)]);
}

#[test]
fn a_char_is_deleted_whole() {
    // "aé🦀|": backspace removes the 4 bytes of 🦀, delete the 2 of é.
    let mut doc = doc_with("aé🦀", &[cursor(7)]);
    doc.delete_backward();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("aé".into(), vec![cursor(3)]));
    let mut doc = doc_with("aé🦀", &[cursor(1)]);
    doc.delete_forward();
    assert_eq!(doc.text().to_string(), "a🦀");
}

#[test]
fn neighbouring_cursors_both_delete() {
    // "ab|c|d": the ranges 1..2 and 2..3 touch.
    let mut doc = doc_with("abcd", &[cursor(2), cursor(3)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "ad");
    assert_eq!(selections(&doc), [cursor(1)]); // they met and merged
}

#[test]
fn deleting_nothing_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(0)]);
    doc.delete_backward();
    let mut at_end = doc_with("ab", &[cursor(2)]);
    at_end.delete_forward();
    assert!(!doc.history().can_undo() && !at_end.history().can_undo());
    assert_eq!(doc.text().to_string(), "ab");
}

#[test]
fn undo_brings_deleted_text_back() {
    let mut doc = doc_with("hello world", &[cursor(5), cursor(11)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "hell worl");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![cursor(5), cursor(11)]));
}

// ---- undo steps ----

#[test]
fn a_typed_word_is_one_step() {
    let mut doc = Document::new();
    for letter in ["w", "o", "r", "d"] {
        doc.insert(letter);
    }
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), (String::new(), vec![cursor(0)]));
    assert!(!doc.history().can_undo());
}

#[test]
fn backspaces_in_a_row_are_one_step() {
    let mut doc = doc_with("hello", &[cursor(5)]);
    for _ in 0..3 {
        doc.delete_backward();
    }
    assert_eq!(doc.text().to_string(), "he");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello".into(), vec![cursor(5)]));
}

#[test]
fn a_new_kind_of_edit_starts_a_new_step() {
    let mut doc = Document::new();
    doc.insert("ab");
    doc.insert("c");
    doc.delete_backward();
    doc.delete_forward(); // nothing after the cursor: no step at all
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
    doc.undo();
    assert_eq!(doc.text().to_string(), "");
}

#[test]
fn a_paste_is_a_step_of_its_own() {
    let mut doc = Document::new();
    doc.insert("a");
    doc.paste("BIG");
    doc.paste("BIG");
    doc.insert("b");
    let mut texts = vec![doc.text().to_string()];
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    assert_eq!(texts, ["aBIGBIGb", "aBIGBIG", "aBIG", "a", ""]);
}

#[test]
fn moving_the_cursor_starts_a_new_step() {
    let mut doc = doc_with("ab", &[cursor(2)]);
    doc.insert("x");
    doc.selections = SelectionSet::single(cursor(0)); // a click
    doc.insert("y");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abx");
}

#[test]
fn break_group_and_undo_close_the_step() {
    let mut doc = Document::new();
    doc.insert("a");
    doc.break_group(); // a pause
    doc.insert("b");
    doc.undo();
    assert_eq!(doc.text().to_string(), "a");
    doc.redo();
    doc.insert("c"); // after redo: a new step
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
}

#[derive(Debug, Clone)]
enum Action {
    /// Type this text.
    Insert(String),
    /// Paste this text.
    Paste(String),
    /// A pause: close the undo step.
    BreakGroup,
    /// Put the selections here (positions picked on the current text).
    Select(Vec<(Index, Index, bool)>),
    /// Backspace.
    DeleteBackward,
    /// The Delete key.
    DeleteForward,
    Undo,
    Redo,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => text(3).prop_map(Action::Insert),
        1 => text(3).prop_map(Action::Paste),
        1 => Just(Action::BreakGroup),
        1 => prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..5).prop_map(Action::Select),
        1 => Just(Action::DeleteBackward),
        1 => Just(Action::DeleteForward),
        1 => Just(Action::Undo),
        1 => Just(Action::Redo),
    ]
}

/// Selections on char boundaries of `text`, picked by `picks`.
fn pick_selections(text: &str, picks: &[(Index, Index, bool)]) -> SelectionSet {
    let boundaries = char_boundaries(text);
    let mut all = picks.iter().map(|(a, h, is_cursor)| {
        let anchor = *a.get(&boundaries);
        Selection::new(anchor, if *is_cursor { anchor } else { *h.get(&boundaries) })
    });
    let primary = all.next().unwrap();
    SelectionSet::new(primary, all)
}

/// `text` with every selection replaced by `typed`, done by hand on a
/// `String`, back to front so earlier ranges stay put.
fn typed_by_hand(text: &str, selections: &SelectionSet, typed: &str) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        out.replace_range(s.range(), typed);
    }
    out
}

/// `text` after Backspace (`backward`) or Delete, done by hand: every
/// selection's text goes, and the char before (after) every cursor.
fn deleted_by_hand(text: &str, selections: &SelectionSet, backward: bool) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        let range = match (s.is_cursor(), backward) {
            (false, _) => s.range(),
            (true, true) => s.head - text[..s.head].chars().next_back().map_or(0, char::len_utf8)..s.head,
            (true, false) => s.head..s.head + text[s.head..].chars().next().map_or(0, char::len_utf8),
        };
        out.replace_range(range, "");
    }
    out
}

/// The model of the history: every version of the text, the selections
/// before and after each step, and which kind of edit may still join
/// the last step.
struct Model {
    versions: Vec<String>,
    /// steps[i]: the selections before and after versions[i] → versions[i + 1].
    steps: Vec<(SelectionSet, SelectionSet)>,
    at: usize,
    open: Option<&'static str>,
}

impl Model {
    /// An edit of `kind` took the text from the current version to `new`
    /// (`changed`: it was recorded), the selections from `before` to
    /// `after`. It joins the last step when that is open for `kind`,
    /// nothing was undone, and the selections continue.
    fn edit(&mut self, kind: &'static str, changed: bool, new: String, before: SelectionSet, after: SelectionSet) {
        if !changed {
            return;
        }
        let joins = kind != "paste"
            && self.open == Some(kind)
            && self.at > 0
            && self.at + 1 == self.versions.len()
            && self.steps[self.at - 1].1 == before;
        if joins {
            self.versions[self.at] = new;
            self.steps[self.at - 1].1 = after;
        } else {
            self.versions.truncate(self.at + 1);
            self.steps.truncate(self.at);
            self.versions.push(new);
            self.steps.push((before, after));
            self.at += 1;
        }
        self.open = Some(kind);
    }
}

proptest! {
    /// Typing, pasting, deleting, selecting, pauses, undo and redo,
    /// against the model. Every returned patch takes the previous text to
    /// the new one.
    #[test]
    fn the_document_agrees_with_a_model(start in text(10), actions in prop::collection::vec(action(), 0..30)) {
        let mut doc = Document::from_str(&start);
        let mut model = Model { versions: vec![start.clone()], steps: Vec::new(), at: 0, open: None };
        for action in actions {
            let old = doc.text().to_string();
            let before = doc.selections().clone();
            match action {
                Action::Insert(ref typed) | Action::Paste(ref typed) => {
                    let paste = matches!(action, Action::Paste(_));
                    let patch = if paste { doc.paste(typed) } else { doc.insert(typed) };
                    let new = typed_by_hand(&old, &before, typed);
                    prop_assert_eq!(patch.apply(&old).unwrap(), new.clone());
                    for s in doc.selections().iter() {
                        prop_assert!(s.is_cursor());
                        prop_assert_eq!(&new[s.head - typed.len()..s.head], typed.as_str());
                    }
                    let changed = new != old || before.iter().any(|s| !s.is_cursor());
                    let kind = if paste { "paste" } else { "typing" };
                    model.edit(kind, changed, new, before, doc.selections().clone());
                }
                Action::DeleteBackward | Action::DeleteForward => {
                    let backward = matches!(action, Action::DeleteBackward);
                    let patch = if backward { doc.delete_backward() } else { doc.delete_forward() };
                    let new = deleted_by_hand(&old, &before, backward);
                    prop_assert_eq!(patch.apply(&old).unwrap(), new.clone());
                    prop_assert!(doc.selections().iter().all(|s| s.is_cursor()));
                    let kind = if backward { "backward" } else { "forward" };
                    model.edit(kind, new != old, new, before, doc.selections().clone());
                }
                Action::Select(picks) => doc.selections = pick_selections(&old, &picks),
                Action::BreakGroup => {
                    doc.break_group();
                    model.open = None;
                }
                Action::Undo => {
                    let patch = doc.undo();
                    model.open = None;
                    prop_assert_eq!(patch.is_some(), model.at > 0);
                    if let Some(patch) = patch {
                        model.at -= 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at].0);
                    }
                }
                Action::Redo => {
                    let patch = doc.redo();
                    model.open = None;
                    prop_assert_eq!(patch.is_some(), model.at + 1 < model.versions.len());
                    if let Some(patch) = patch {
                        model.at += 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at - 1].1);
                    }
                }
            }
            prop_assert_eq!(doc.text().to_string(), model.versions[model.at].clone());
            for s in doc.selections().iter() {
                prop_assert!(s.end() <= doc.text().len() && doc.text().is_char_boundary(s.start()) && doc.text().is_char_boundary(s.end()));
            }
        }
    }
}
