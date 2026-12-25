//! The editor-facing API: text, selections and history tied together.

use crate::change::{Operation, Patch};
use crate::history::{History, Transaction};
use crate::selection::SelectionSet;
use crate::text::PieceTree;

/// A document being edited: its text, its selections and its history,
/// always describing the same version.
///
/// - The selections always fit the text: inside it, on char boundaries.
/// - The last step done in the history ends in exactly this text.
///
/// The layers below can't promise this, each seeing only its own part,
/// so every change goes through one place (`change`) that applies the
/// patch to the text, maps the selections and records the step, in that
/// order. Undo and redo apply a recorded step the same way.
///
/// Commands never fail: they build their edits from the selections,
/// which the document keeps valid. A failure inside would be a bug in
/// texere, so it panics (see "Errors" in PLAN.md).
///
/// Every command returns the patch it applied, for whoever else follows
/// the text (a language server, syntax highlighting, the view).
#[derive(Debug, Default)]
pub struct Document {
    text: PieceTree,
    selections: SelectionSet,
    history: History,
}

impl Document {
    /// An empty document with a cursor at 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// A document holding `text`, with a cursor at its start and no
    /// history.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        Self {
            text: PieceTree::from_str(text),
            ..Self::default()
        }
    }

    /// The text.
    pub fn text(&self) -> &PieceTree {
        &self.text
    }

    /// The selections, in document order.
    pub fn selections(&self) -> &SelectionSet {
        &self.selections
    }

    /// The undo history.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Type or paste `text` at every selection: it replaces what is
    /// selected, or goes in at the cursor. Every selection becomes a
    /// cursor right after its copy of `text`.
    pub fn insert(&mut self, text: &str) -> Patch {
        let patch = Patch::from_edits(&self.text, self.selections.edits(text))
            .expect("edits from the selections fit the text");
        self.change(patch)
    }

    /// Take back the last step: the text and the selections return to
    /// how they were before it. Returns the patch applied (the step's
    /// inverse), or `None` if there is nothing to undo.
    pub fn undo(&mut self) -> Option<Patch> {
        let step = self.history.undo()?;
        self.text.apply(step.inverse()).expect("a step undoes into the text it left");
        self.selections = step.selections_before().clone();
        Some(step.inverse().clone())
    }

    /// Do again the last step undone: the text and the selections return
    /// to how they were after it. Returns the patch applied, or `None`
    /// if there is nothing to redo.
    pub fn redo(&mut self) -> Option<Patch> {
        let step = self.history.redo()?;
        self.text.apply(step.patch()).expect("a step redoes from the text it started on");
        self.selections = step.selections_after().clone();
        Some(step.patch().clone())
    }

    /// The one way the text changes: the step is made (its inverse read
    /// from the text *before* applying), the text changed, the
    /// selections mapped, the step recorded.
    ///
    /// A patch that changes nothing (typing "" at cursors) is not
    /// recorded: undo would seem to do nothing.
    fn change(&mut self, patch: Patch) -> Patch {
        if changes_nothing(&patch) {
            return patch;
        }
        let after = self.selections.map(&patch).expect("the selections fit the text");
        let step = Transaction::new(&self.text, patch, self.selections.clone(), after.clone())
            .expect("the patch was made for this text");
        self.text.apply(step.patch()).expect("the patch was made for this text");
        self.selections = after;
        let patch = step.patch().clone();
        self.history.record(step);
        patch
    }
}

/// Does `patch` leave every document as it was? Then it has no deletes
/// and no inserts (canonical form: an empty patch or one `Retain`).
fn changes_nothing(patch: &Patch) -> bool {
    patch.ops().all(|op| matches!(op, Operation::Retain(_)))
}

#[cfg(test)]
mod tests;
