//! Lazy groups: the same steps eager merging gives, composed once.

use super::*;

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

#[test]
fn an_open_group_counts_exactly_what_it_keeps() {
    let mut history = History::new();
    let first = Transaction::new("", patch("", &[(0..0, "a")]), cursor(0), cursor(1)).unwrap();
    let second = Transaction::new("a", patch("a", &[(1..1, "b")]), cursor(1), cursor(2)).unwrap();
    let step = first.size();
    // A joined part keeps its patch, its inverse and the selections after.
    let part = second.patch().size()
        + second.inverse().size()
        + second.selections_after().len() * size_of::<Selection>();
    history.record(first);
    assert!(history.record_merged(second));
    assert_eq!(history.size(), step + part);
}

#[test]
fn debug_shows_a_summary_not_the_steps() {
    let mut editor = Editor::new("");
    editor.type_at(0, "a");
    assert!(editor.type_merged("b"));
    assert!(editor.type_merged("c"));
    let history = &editor.history;
    assert_eq!(
        format!("{history:?}"),
        format!(
            "History {{ steps: 1, current: 1, saved: Some(0), open_parts: 2, size: {}, limit: {DEFAULT_LIMIT} }}",
            history.size()
        )
    );
}
