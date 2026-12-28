use proptest::prelude::*;

use super::*;
use crate::change::Edit;
use crate::selection::Selection;
use crate::testing::{make_edits, raw_edits, text};

/// The patch of `edits` on `doc`.
fn patch(doc: &str, edits: &[(std::ops::Range<usize>, &'static str)]) -> Patch {
    Patch::from_edits(doc, edits.iter().map(|(r, t)| Edit::new(r.clone(), *t))).unwrap()
}

fn cursor(pos: usize) -> SelectionSet {
    SelectionSet::single(Selection::cursor(pos))
}

#[test]
fn undo_puts_back_deleted_text() {
    // "hello world", "world" selected and deleted.
    let doc = "hello world";
    let before = SelectionSet::single(Selection::new(6, 11));
    let t = Transaction::new(doc, patch(doc, &[(6..11, "")]), before.clone(), cursor(6)).unwrap();
    let after = t.patch().apply(doc).unwrap();
    assert_eq!(after, "hello ");
    assert_eq!(t.inverse().apply(&after).unwrap(), doc);
    assert_eq!((t.selections_before(), t.selections_after()), (&before, &cursor(6)));
}

#[test]
fn a_transaction_for_another_document_is_refused() {
    let p = patch("hello", &[(5..5, "!")]);
    assert_eq!(
        Transaction::new("hi", p, cursor(0), cursor(0)),
        Err(ApplyError::LengthMismatch { expected: 5, actual: 2 })
    );
}

#[test]
fn typed_letters_merge_into_one_step() {
    let mut doc = String::from("ab");
    let mut word: Option<Transaction> = None;
    for (i, letter) in ["x", "y", "z"].into_iter().enumerate() {
        let at = 1 + i;
        let t = Transaction::new(doc.as_str(), patch(&doc, &[(at..at, letter)]), cursor(at), cursor(at + 1))
            .unwrap();
        doc = t.patch().apply(&doc).unwrap();
        word = Some(match word {
            Some(w) => w.merge(&t).unwrap(),
            None => t,
        });
    }
    let word = word.unwrap();
    assert_eq!(doc, "axyzb");
    assert_eq!(word.patch(), &patch("ab", &[(1..1, "xyz")]));
    assert_eq!(word.inverse().apply(&doc).unwrap(), "ab");
    assert_eq!((word.selections_before(), word.selections_after()), (&cursor(1), &cursor(4)));
}

#[test]
fn merging_steps_that_do_not_follow_is_refused() {
    let first = Transaction::new("ab", patch("ab", &[(1..1, "x")]), cursor(1), cursor(2)).unwrap();
    let unrelated = first.clone(); // made for "ab", but first leaves "axb"
    // unrelated expects 2 bytes, first leaves 3.
    assert_eq!(first.merge(&unrelated), Err(ApplyError::LengthMismatch { expected: 2, actual: 3 }));
}

// ---- History ----

/// The smallest editor: text, selections, history, as the document
/// layer will tie them together.
struct Editor {
    text: String,
    selections: SelectionSet,
    history: History,
}

impl Editor {
    fn new(text: &str) -> Self {
        Self { text: text.to_string(), selections: cursor(0), history: History::new() }
    }

    /// Apply `patch`, leave the selections at `after`, record the step:
    /// merged into the last one if `merge` and it can be. Returns whether
    /// it was merged.
    fn change(&mut self, patch: Patch, after: SelectionSet, merge: bool) -> bool {
        let before = self.selections.clone();
        let t = Transaction::new(self.text.as_str(), patch, before, after.clone()).unwrap();
        self.text = t.patch().apply(&self.text).unwrap();
        self.selections = after;
        if merge {
            self.history.record_merged(t)
        } else {
            self.history.record(t);
            false
        }
    }

    /// Type `text` at `at` with a single cursor, as a new step.
    fn type_at(&mut self, at: usize, text: &'static str) {
        let p = patch(&self.text, &[(at..at, text)]);
        self.change(p, cursor(at + text.len()), false);
    }

    /// Type `text` at the cursor, merged into the last step if it can be.
    fn type_merged(&mut self, text: &'static str) -> bool {
        let at = self.selections.primary().head;
        let p = patch(&self.text, &[(at..at, text)]);
        self.change(p, cursor(at + text.len()), true)
    }

    fn undo(&mut self) -> bool {
        let Some(t) = self.history.undo() else { return false };
        self.text = t.inverse().apply(&self.text).unwrap();
        self.selections = t.selections_before().clone();
        true
    }

    fn redo(&mut self) -> bool {
        let Some(t) = self.history.redo() else { return false };
        self.text = t.patch().apply(&self.text).unwrap();
        self.selections = t.selections_after().clone();
        true
    }
}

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
    assert_eq!((editor.text.as_str(), &editor.selections), ("ab", &cursor(2)));
    assert!(editor.undo());
    assert_eq!((editor.text.as_str(), &editor.selections), ("", &cursor(0)));
    assert!(!editor.undo()); // the start of history
    assert!(editor.history.can_redo());

    assert!(editor.redo());
    assert!(editor.redo());
    assert_eq!((editor.text.as_str(), &editor.selections), ("abcd", &cursor(4)));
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
    assert_eq!((editor.text.as_str(), &editor.selections), ("", &cursor(0)));
    assert!(!editor.undo()); // it was one step
    assert!(editor.redo());
    assert_eq!((editor.text.as_str(), &editor.selections), ("abc", &cursor(3)));
}

#[test]
fn a_cursor_moved_elsewhere_starts_a_new_step() {
    let mut editor = Editor::new("");
    editor.type_merged("ab");
    editor.selections = cursor(0); // a click at the start
    assert!(!editor.type_merged("x"));
    assert_eq!(editor.text, "xab");
    editor.undo();
    assert_eq!((editor.text.as_str(), &editor.selections), ("ab", &cursor(0)));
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

#[derive(Debug, Clone)]
enum GroupingAction {
    /// Edits, and whether to ask for a merge.
    Change(Vec<crate::testing::RawEdit>, bool),
    /// Put the cursor somewhere, without a change.
    Move(proptest::sample::Index),
    /// Mark the text as saved.
    Save,
    Undo,
    Redo,
}

fn grouping_action() -> impl Strategy<Value = GroupingAction> {
    prop_oneof![
        3 => (raw_edits(), any::<bool>()).prop_map(|(raw, merge)| GroupingAction::Change(raw, merge)),
        1 => any::<proptest::sample::Index>().prop_map(GroupingAction::Move),
        1 => Just(GroupingAction::Save),
        1 => Just(GroupingAction::Undo),
        1 => Just(GroupingAction::Redo),
    ]
}

#[test]
fn a_long_group_undoes_at_once() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    for _ in 0..1000 {
        assert!(editor.type_merged("b"));
    }
    assert_eq!(editor.text.len(), 1001);
    assert!(editor.undo());
    assert_eq!(editor.text, "");
    assert!(!editor.history.can_undo());
    assert!(editor.redo());
    assert_eq!(editor.text.len(), 1001);
}

/// History as it was before open groups: every merge composed at once.
/// The model for the lazy one, which must give the same steps.
#[derive(Default)]
struct EagerHistory {
    steps: Vec<Transaction>,
    current: usize,
    saved: Option<usize>,
}

impl EagerHistory {
    fn record(&mut self, t: Transaction) {
        if self.saved > Some(self.current) {
            self.saved = None;
        }
        self.steps.truncate(self.current);
        self.steps.push(t);
        self.current += 1;
    }

    fn record_merged(&mut self, t: Transaction) -> bool {
        if self.current == self.steps.len()
            && self.saved != Some(self.current)
            && let Some(last) = self.steps.last_mut()
            && last.selections_after() == t.selections_before()
            && let Ok(merged) = last.merge(&t)
        {
            *last = merged;
            return true;
        }
        self.record(t);
        false
    }

    fn undo(&mut self) -> Option<&Transaction> {
        self.current = self.current.checked_sub(1)?;
        Some(&self.steps[self.current])
    }

    fn redo(&mut self) -> Option<&Transaction> {
        let step = self.steps.get(self.current)?;
        self.current += 1;
        Some(step)
    }
}

proptest! {
    /// Lazy groups are invisible: random changes (joined or not), cursor
    /// moves, saves, undos and redos give the same answers and the same
    /// steps as composing every join at once. Patches are canonical and
    /// composition associative, so the steps are equal, not just alike.
    #[test]
    fn lazy_groups_give_the_steps_eager_merging_gives(
        start in text(10),
        actions in prop::collection::vec(grouping_action(), 0..40),
    ) {
        let mut text = start.clone();
        let mut selections = cursor(0);
        let mut lazy = History::new();
        let mut eager = EagerHistory { saved: Some(0), ..EagerHistory::default() };
        for action in actions {
            match action {
                GroupingAction::Change(raw, merge) => {
                    let p = Patch::from_edits(text.as_str(), make_edits(&text, raw)).unwrap();
                    let after = cursor(p.len_after());
                    let t = Transaction::new(text.as_str(), p, selections.clone(), after.clone()).unwrap();
                    text = t.patch().apply(&text).unwrap();
                    selections = after;
                    let (a, b) = if merge {
                        (lazy.record_merged(t.clone()), eager.record_merged(t))
                    } else {
                        lazy.record(t.clone());
                        eager.record(t);
                        (false, false)
                    };
                    prop_assert_eq!(a, b, "merged");
                }
                GroupingAction::Move(at) => selections = cursor(at.index(text.len() + 1)),
                GroupingAction::Save => {
                    lazy.mark_saved();
                    eager.saved = Some(eager.current);
                }
                GroupingAction::Undo => {
                    let a = lazy.undo().cloned();
                    prop_assert_eq!(&a, &eager.undo().cloned());
                    if let Some(t) = a {
                        text = t.inverse().apply(&text).unwrap();
                        selections = t.selections_before().clone();
                    }
                }
                GroupingAction::Redo => {
                    let a = lazy.redo().cloned();
                    prop_assert_eq!(&a, &eager.redo().cloned());
                    if let Some(t) = a {
                        text = t.patch().apply(&text).unwrap();
                        selections = t.selections_after().clone();
                    }
                }
            }
            prop_assert_eq!(lazy.is_saved(), eager.saved == Some(eager.current));
            prop_assert_eq!(lazy.can_undo(), eager.current > 0);
            prop_assert_eq!(lazy.can_redo(), eager.current < eager.steps.len());
            // The size counts the steps and the open group.
            let steps: usize = lazy.steps.iter().map(Transaction::size).sum();
            prop_assert_eq!(lazy.size(), steps + lazy.open.as_ref().map_or(0, |open| open.size));
        }
        // Settled, every step is the eager one.
        lazy.settle();
        prop_assert_eq!(&lazy.steps, &eager.steps);
    }

    /// The balanced fold composes to what composing one after another
    /// does.
    #[test]
    fn a_balanced_fold_composes_as_a_left_fold(
        start in text(10),
        edits in prop::collection::vec(raw_edits(), 1..12),
    ) {
        let mut doc = start;
        let mut patches = Vec::new();
        for raw in edits {
            let p = Patch::from_edits(doc.as_str(), make_edits(&doc, raw)).unwrap();
            doc = p.apply(&doc).unwrap();
            patches.push(p);
        }
        let left = patches.iter().skip(1).fold(patches[0].clone(), |acc, p| acc.compose(p).unwrap());
        prop_assert_eq!(compose_all(patches), left);
    }
}
