//! Property tests: history against a list of versions.

use super::*;

proptest! {
    /// Undo after the change gives the old document, redo after undo the
    /// new one.
    #[test]
    fn undo_and_redo_go_back_and_forth(doc in text(20), raw in raw_edits()) {
        let p = Patch::from_edits(doc.as_str(), make_edits(&doc, raw)).unwrap();
        let t = Transaction::new(doc.as_str(), p, cursor(0), cursor(0)).unwrap();
        let after = t.patch().apply(&doc).unwrap();
        let undone = t.inverse().apply(&after).unwrap();
        prop_assert_eq!(&undone, &doc);
        prop_assert_eq!(t.patch().apply(&undone).unwrap(), after);
    }

    /// A merged transaction does what both do one after the other, and
    /// its undo takes both back.
    #[test]
    fn a_merged_step_is_both_steps(doc in text(20), raw1 in raw_edits(), raw2 in raw_edits()) {
        let p1 = Patch::from_edits(doc.as_str(), make_edits(&doc, raw1)).unwrap();
        let t1 = Transaction::new(doc.as_str(), p1, cursor(0), cursor(1)).unwrap();
        let doc1 = t1.patch().apply(&doc).unwrap();
        let p2 = Patch::from_edits(doc1.as_str(), make_edits(&doc1, raw2)).unwrap();
        let t2 = Transaction::new(doc1.as_str(), p2, cursor(1), cursor(2)).unwrap();
        let doc2 = t2.patch().apply(&doc1).unwrap();

        let both = t1.merge(&t2).unwrap();
        prop_assert_eq!(both.patch().apply(&doc).unwrap(), doc2.clone());
        prop_assert_eq!(both.inverse().apply(&doc2).unwrap(), doc);
        prop_assert_eq!((both.selections_before(), both.selections_after()), (&cursor(0), &cursor(2)));
    }
    /// Random changes, undos and redos agree with a model that keeps
    /// every version of the text: undo goes to the version before, redo
    /// to the one after, and a change drops the versions after it.
    ///
    /// With a small size limit, the oldest steps go: the model drops as
    /// many of its oldest versions, and the rest must still agree. The
    /// size is the sum of the steps', and within the limit unless only
    /// the newest step is left.
    #[test]
    fn history_agrees_with_a_list_of_versions(
        start in text(10),
        actions in prop::collection::vec(action(), 0..20),
        limit in 0..3000usize,
    ) {
        let mut editor = Editor::new(&start);
        editor.history.set_limit(limit);
        editor.selections = cursor(start.len());
        // Every version: the text and the selections left with it.
        let mut versions = vec![(start.clone(), cursor(start.len()))];
        let mut at = 0;
        for action in actions {
            match action {
                Action::Change(raw) => {
                    let p = Patch::from_edits(editor.text.as_str(), make_edits(&editor.text, raw)).unwrap();
                    let new_len = p.len_after();
                    editor.change(p, cursor(new_len), false);
                    versions.truncate(at + 1);
                    versions.push((editor.text.clone(), cursor(new_len)));
                    at += 1;
                    let history = &editor.history;
                    let dropped = versions.len() - 1 - history.steps.len();
                    prop_assert!(dropped <= at, "only done steps are dropped");
                    versions.drain(..dropped);
                    at -= dropped;
                    let sum: usize = history.steps.iter().map(Transaction::size).sum();
                    prop_assert_eq!(history.size(), sum);
                    prop_assert!(history.size() <= limit || history.steps.len() == 1);
                }
                Action::Undo => {
                    prop_assert_eq!(editor.undo(), at > 0);
                    at = at.saturating_sub(1);
                }
                Action::Redo => {
                    prop_assert_eq!(editor.redo(), at + 1 < versions.len());
                    at = (at + 1).min(versions.len() - 1);
                }
            }
            prop_assert_eq!(&editor.text, &versions[at].0);
            prop_assert_eq!(&editor.selections, &versions[at].1);
            prop_assert_eq!(editor.history.can_undo(), at > 0);
            prop_assert_eq!(editor.history.can_redo(), at + 1 < versions.len());
        }
    }
    /// With merging, undo still goes back to the versions the model
    /// keeps: a merged change replaces the model's last version instead
    /// of adding one. Merges only happen with nothing to redo and a step
    /// to merge into. The saved marker follows a model too: saved while
    /// the model is at the version that was saved, and that version is
    /// still the text it was then.
    #[test]
    fn merged_steps_undo_together(
        start in text(10),
        actions in prop::collection::vec(grouping_action(), 0..20),
    ) {
        let mut editor = Editor::new(&start);
        let mut versions = vec![start.clone()];
        let mut at = 0;
        // The index of the saved version and its text then.
        let mut saved = Some((0, start.clone()));
        for action in actions {
            match action {
                GroupingAction::Save => {
                    editor.history.mark_saved();
                    saved = Some((at, editor.text.clone()));
                }
                GroupingAction::Change(raw, merge) => {
                    let p = Patch::from_edits(editor.text.as_str(), make_edits(&editor.text, raw)).unwrap();
                    let new_len = p.len_after();
                    let ends_saved = saved.as_ref().is_some_and(|(i, _)| *i == at);
                    let could_merge = merge && at > 0 && at + 1 == versions.len() && !ends_saved;
                    if saved.as_ref().is_some_and(|(i, _)| *i > at) {
                        saved = None; // dropped with the redo steps
                    }
                    let merged = editor.change(p, cursor(new_len), merge);
                    prop_assert!(!merged || could_merge);
                    versions.truncate(at + 1);
                    if merged {
                        versions[at] = editor.text.clone();
                    } else {
                        versions.push(editor.text.clone());
                        at += 1;
                    }
                }
                GroupingAction::Move(pos) => editor.selections = cursor(pos.index(editor.text.len() + 1)),
                GroupingAction::Undo => {
                    prop_assert_eq!(editor.undo(), at > 0);
                    at = at.saturating_sub(1);
                }
                GroupingAction::Redo => {
                    prop_assert_eq!(editor.redo(), at + 1 < versions.len());
                    at = (at + 1).min(versions.len() - 1);
                }
            }
            prop_assert_eq!(&editor.text, &versions[at]);
            let is_saved = saved.as_ref().is_some_and(|(i, text)| *i == at && *text == editor.text);
            prop_assert_eq!(editor.history.is_saved(), is_saved);
        }
    }
}

#[derive(Debug, Clone)]
enum Action {
    Change(Vec<crate::testing::RawEdit>),
    Undo,
    Redo,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        2 => raw_edits().prop_map(Action::Change),
        1 => Just(Action::Undo),
        1 => Just(Action::Redo),
    ]
}
