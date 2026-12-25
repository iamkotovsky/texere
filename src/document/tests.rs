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

#[derive(Debug, Clone)]
enum Action {
    /// Type this text.
    Insert(String),
    /// Put the selections here (positions picked on the current text).
    Select(Vec<(Index, Index, bool)>),
    Undo,
    Redo,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => text(3).prop_map(Action::Insert),
        1 => prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..5).prop_map(Action::Select),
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

proptest! {
    /// Typing, selecting, undo and redo, against a model that keeps every
    /// version of the text and the selections of every step. Every
    /// returned patch takes the previous text to the new one.
    #[test]
    fn the_document_agrees_with_a_model(start in text(10), actions in prop::collection::vec(action(), 0..20)) {
        let mut doc = Document::from_str(&start);
        let mut versions = vec![start.clone()];
        // steps[i]: the selections before and after the step from
        // versions[i] to versions[i + 1].
        let mut steps: Vec<(SelectionSet, SelectionSet)> = Vec::new();
        let mut at = 0;
        for action in actions {
            let old = doc.text().to_string();
            match action {
                Action::Insert(typed) => {
                    let before = doc.selections().clone();
                    let patch = doc.insert(&typed);
                    let new = typed_by_hand(&old, &before, &typed);
                    prop_assert_eq!(patch.apply(&old).unwrap(), new.clone());
                    for s in doc.selections().iter() {
                        prop_assert!(s.is_cursor());
                        prop_assert_eq!(&new[s.head - typed.len()..s.head], typed.as_str());
                    }
                    if new != old || before.iter().any(|s| !s.is_cursor()) {
                        versions.truncate(at + 1);
                        steps.truncate(at);
                        versions.push(new);
                        steps.push((before, doc.selections().clone()));
                        at += 1;
                    }
                }
                Action::Select(picks) => doc.selections = pick_selections(&old, &picks),
                Action::Undo => {
                    let patch = doc.undo();
                    prop_assert_eq!(patch.is_some(), at > 0);
                    if let Some(patch) = patch {
                        at -= 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), versions[at].clone());
                        prop_assert_eq!(doc.selections(), &steps[at].0);
                    }
                }
                Action::Redo => {
                    let patch = doc.redo();
                    prop_assert_eq!(patch.is_some(), at + 1 < versions.len());
                    if let Some(patch) = patch {
                        at += 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), versions[at].clone());
                        prop_assert_eq!(doc.selections(), &steps[at - 1].1);
                    }
                }
            }
            prop_assert_eq!(doc.text().to_string(), versions[at].clone());
            for s in doc.selections().iter() {
                prop_assert!(s.end() <= doc.text().len() && doc.text().is_char_boundary(s.start()) && doc.text().is_char_boundary(s.end()));
            }
        }
    }
}
