//! The change log: versions, and the changes since one.

use super::*;

/// `text` with every patch since `version` applied: what a consumer
/// that saw `text` at `version` gets by replaying the log.
fn replayed(doc: &Document, text: &str, version: Version) -> String {
    doc.changes_since(version).unwrap().fold(text.to_string(), |t, p| p.apply(&t).unwrap())
}

#[test]
fn every_applied_patch_makes_a_new_version() {
    let mut doc = Document::from_str("ab");
    let start = doc.version();
    move_right(&mut doc, false); // no text changed: the same version
    assert_eq!(doc.version(), start);
    type_text(&mut doc, "x");
    let typed = doc.version();
    assert_ne!(typed, start);
    doc.undo(); // back to "ab", but a version of its own: undo moves on
    let undone = doc.version();
    assert!(undone != start && undone != typed);
    doc.redo();
    assert_eq!(doc.changes_since(start).unwrap().len(), 3);
}

#[test]
fn the_changes_since_a_version_replay_the_text() {
    let mut doc = Document::from_str("hello");
    let (v0, t0) = (doc.version(), doc.text().to_string());
    type_text(&mut doc, "a");
    let (v1, t1) = (doc.version(), doc.text().to_string());
    delete_backward(&mut doc);
    delete_backward(&mut doc);
    doc.undo();
    type_text(&mut doc, "bc");
    let now = doc.text().to_string();
    assert_eq!(replayed(&doc, &t0, v0), now);
    assert_eq!(replayed(&doc, &t1, v1), now);
    assert_eq!(doc.changes_since_composed(v0).unwrap().apply(&t0).unwrap(), now);
}

#[test]
fn nothing_changed_since_the_current_version() {
    let mut doc = Document::from_str("abc");
    type_text(&mut doc, "x");
    let now = doc.version();
    assert_eq!(doc.changes_since(now).unwrap().len(), 0);
    assert!(doc.changes_since_composed(now).unwrap().is_identity());
    assert_eq!(doc.changes_since_composed(now).unwrap().len_before(), 4);
}

#[test]
fn past_the_limit_old_versions_are_too_old_but_the_newest_patch_stays() {
    let mut doc = Document::from_str("");
    doc.set_change_log_limit(0);
    let v0 = doc.version();
    type_text(&mut doc, "a");
    let v1 = doc.version();
    type_text(&mut doc, "b");
    assert_eq!(doc.changes_since(v0).err(), Some(LogError::TooOld));
    assert_eq!(doc.changes_since(v1).unwrap().len(), 1); // one behind still catches up
}

#[test]
fn a_version_of_another_document_is_refused() {
    let one = Document::from_str("same");
    let other = Document::from_str("same");
    assert_eq!(other.changes_since(one.version()).err(), Some(LogError::OtherDocument));
}

/// One step of a random editing session, for the properties here and
/// in `tracked`.
#[derive(Debug, Clone)]
pub(super) enum Action {
    Type(String),
    Backspace,
    Left,
    Undo,
    Redo,
}

pub(super) fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => "[a-c\n]{1,3}".prop_map(Action::Type),
        2 => Just(Action::Backspace),
        1 => Just(Action::Left),
        1 => Just(Action::Undo),
        1 => Just(Action::Redo),
    ]
}

pub(super) fn perform(doc: &mut Document, action: &Action) {
    match action {
        Action::Type(s) => {
            type_text(doc, s);
        }
        Action::Backspace => {
            delete_backward(doc);
        }
        Action::Left => move_left(doc, false),
        Action::Undo => {
            doc.undo();
        }
        Action::Redo => {
            doc.redo();
        }
    }
}

proptest! {
    /// From every version seen along the way, replaying the log (patch
    /// by patch, or composed) gives the text as it is now.
    #[test]
    fn every_version_replays_to_the_current_text(start in lines_text(12), actions in prop::collection::vec(action(), 0..24)) {
        let mut doc = Document::from_str(&start);
        let mut seen = vec![(doc.version(), doc.text().to_string())];
        for a in &actions {
            perform(&mut doc, a);
            seen.push((doc.version(), doc.text().to_string()));
        }
        let now = doc.text().to_string();
        for (version, text) in &seen {
            prop_assert_eq!(&replayed(&doc, text, *version), &now);
            prop_assert_eq!(&doc.changes_since_composed(*version).unwrap().apply(text).unwrap(), &now);
        }
    }
}
