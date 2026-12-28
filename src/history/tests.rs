use proptest::prelude::*;

use super::group::compose_all;
use super::*;
use crate::change::{ApplyError, Edit, Patch};
use crate::selection::{Selection, SelectionSet};
use crate::testing::{make_edits, raw_edits, text};

mod group;
mod props;
mod transaction;
mod undo;

/// The patch of `edits` on `doc`.
fn patch(doc: &str, edits: &[(std::ops::Range<usize>, &'static str)]) -> Patch {
    Patch::from_edits(doc, edits.iter().map(|(r, t)| Edit::new(r.clone(), *t))).unwrap()
}

fn cursor(pos: usize) -> SelectionSet {
    SelectionSet::single(Selection::cursor(pos))
}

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
