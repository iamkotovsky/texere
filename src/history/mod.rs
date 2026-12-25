//! Undo/redo history: transactions holding a change, its inverse, and
//! the selections before and after it.

use crate::change::{ApplyError, Patch, TextSource};
use crate::selection::SelectionSet;

/// One undo step: a change to the document, the change that takes it
/// back, and where the selections were on either side.
///
/// ```text
///            patch, selections_after
/// before  ────────────────────────────▶  after
///         ◀────────────────────────────
///            inverse, selections_before
/// ```
///
/// Undo applies `inverse` and restores `selections_before`; redo applies
/// `patch` again and restores `selections_after`.
///
/// The inverse is computed once, when the transaction is made, from the
/// document *before* the change: a `Patch` only knows how many bytes it
/// deletes, and the deleted text exists only in the old document. From
/// then on the transaction carries all the text it needs (a `Patch`
/// owns its text), so nothing in it points into the text storage, and
/// `PieceTree::compact` can drop old buffers safely.
///
/// The selections after the change are stored, not computed by mapping
/// the ones before: a command may leave them anywhere (a paste can
/// select what it pasted).
///
/// The fields are private so that `inverse` always undoes `patch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    patch: Patch,
    inverse: Patch,
    selections_before: SelectionSet,
    selections_after: SelectionSet,
}

impl Transaction {
    /// The transaction of `patch`, about to be applied to `doc`.
    ///
    /// Call it before applying the patch: the inverse is read from `doc`.
    ///
    /// # Errors
    ///
    /// As [`Patch::invert`]: `doc` must be the document `patch` was made
    /// for.
    pub fn new<D: TextSource + ?Sized>(
        doc: &D,
        patch: Patch,
        selections_before: SelectionSet,
        selections_after: SelectionSet,
    ) -> Result<Self, ApplyError> {
        let inverse = patch.invert(doc)?;
        Ok(Self {
            patch,
            inverse,
            selections_before,
            selections_after,
        })
    }

    /// The change: the document before → after. Applied by redo.
    pub fn patch(&self) -> &Patch {
        &self.patch
    }

    /// The change back: the document after → before. Applied by undo.
    pub fn inverse(&self) -> &Patch {
        &self.inverse
    }

    /// The selections before the change, restored by undo.
    pub fn selections_before(&self) -> &SelectionSet {
        &self.selections_before
    }

    /// The selections after the change, restored by redo.
    pub fn selections_after(&self) -> &SelectionSet {
        &self.selections_after
    }

    /// `self` followed by `next` as one transaction: one undo step for
    /// both, as when typing a word letter by letter.
    ///
    /// ```text
    /// patch     = self.patch ∘ next.patch        doc0 → doc1 → doc2
    /// inverse   = next.inverse ∘ self.inverse    doc2 → doc1 → doc0
    /// selections: before from self, after from next
    /// ```
    ///
    /// The inverses go in reverse order, as taking off shoes after socks:
    /// the last change is undone first.
    ///
    /// Merging does not decide *whether* two steps belong together (a
    /// pause, a different kind of edit, a jump elsewhere); the caller
    /// does.
    ///
    /// # Errors
    ///
    /// [`ApplyError::LengthMismatch`] if `next` was not made for the
    /// document `self` leaves (see [`Patch::compose`]).
    pub fn merge(&self, next: &Self) -> Result<Self, ApplyError> {
        Ok(Self {
            patch: self.patch.compose(&next.patch)?,
            inverse: next.inverse.compose(&self.inverse)?,
            selections_before: self.selections_before.clone(),
            selections_after: next.selections_after.clone(),
        })
    }
}

/// Undo and redo: a linear list of transactions and a position in it.
///
/// ```text
/// steps:    [ A  B  C  D ]
///                  ▲
///               current = 2: A and B are done, C and D can be redone
/// ```
///
/// - `undo` steps back over B and returns it: the caller applies its
///   inverse and restores its selections before.
/// - `redo` steps forward over C and returns it: the caller applies its
///   patch and restores its selections after.
/// - `record` drops C and D (a new change after undo starts a new line
///   of history) and appends the new step.
///
/// History never touches the text itself: it hands out transactions,
/// and the document applies them.
///
/// One list and an index rather than an undo and a redo stack: undo and
/// redo only move the index, nothing moves between lists.
#[derive(Debug, Clone)]
pub struct History {
    steps: Vec<Transaction>,
    /// The number of steps done: `steps[..current]` are done,
    /// `steps[current..]` are undone and can be redone.
    current: usize,
    /// The value of `current` when the text was last saved, or `None`
    /// if no point in history has the saved text any more.
    saved: Option<usize>,
}

impl Default for History {
    /// An empty history whose start is saved: a document just opened (or
    /// just created) has nothing to save.
    fn default() -> Self {
        Self { steps: Vec::new(), current: 0, saved: Some(0) }
    }
}

impl History {
    /// An empty history: nothing to undo or redo.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a change that was just applied. Steps undone before it are
    /// dropped: redo can't bring them back after a new change.
    pub fn record(&mut self, transaction: Transaction) {
        if self.saved > Some(self.current) {
            self.saved = None; // the saved text was in the steps dropped
        }
        self.steps.truncate(self.current);
        self.steps.push(transaction);
        self.current += 1;
    }

    /// Record a change that was just applied, as part of the last step
    /// if it continues it, else as a new step. Returns whether it was
    /// merged.
    ///
    /// For grouping: typing a word letter by letter should be one undo
    /// step. *When* to ask for a merge (the same kind of edit, no pause,
    /// within a word) is for the caller to decide; history knows nothing
    /// about time or keys. It only checks that a merge makes sense:
    ///
    /// - nothing was undone: merging would change a step the user can
    ///   still redo, and a change after undo starts a new line anyway;
    /// - the change continues the last step: its selections before are
    ///   the last step's selections after, so the cursor did not move
    ///   elsewhere in between (a click, an arrow key);
    /// - the last step doesn't end in the saved text: merging would change
    ///   it, and undo could no longer go back to what was saved;
    /// - the two fit together (`Transaction::merge`).
    ///
    /// ```text
    /// type "a", "b", "c" (merged)     steps: ["abc"]
    /// click elsewhere, type "x"       steps: ["abc", "x"]
    /// ```
    ///
    /// Each merge composes the step with the change, linear in both: a
    /// group of typed letters stays small, as does the work.
    pub fn record_merged(&mut self, transaction: Transaction) -> bool {
        if !self.can_redo()
            && self.saved != Some(self.current)
            && let Some(last) = self.steps.last_mut()
            && last.selections_after() == transaction.selections_before()
            && let Ok(merged) = last.merge(&transaction)
        {
            *last = merged;
            return true;
        }
        self.record(transaction);
        false
    }

    /// The step to undo, or `None` at the start of history. The caller
    /// applies its `inverse` and restores its `selections_before`.
    pub fn undo(&mut self) -> Option<&Transaction> {
        self.current = self.current.checked_sub(1)?;
        Some(&self.steps[self.current])
    }

    /// The step to redo, or `None` if nothing was undone (or a change was
    /// recorded since). The caller applies its `patch` and restores its
    /// `selections_after`.
    pub fn redo(&mut self) -> Option<&Transaction> {
        let step = self.steps.get(self.current)?;
        self.current += 1;
        Some(step)
    }

    /// Mark the text as it is now, after the steps done, as saved.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.current);
    }

    /// Is the text as it was when last marked saved? Undo and redo can
    /// come back to it; a change after undoing past it can't.
    ///
    /// ```text
    /// type "a", save, type "b"    is_saved: false
    /// undo                        is_saved: true  ("a", as saved)
    /// undo, type "c"              is_saved: false, for good
    /// ```
    ///
    /// Only the path through history counts: typing "x" and deleting it
    /// again gives the saved text back, but two steps away from it.
    pub fn is_saved(&self) -> bool {
        self.saved == Some(self.current)
    }

    /// Is there a step to undo?
    pub fn can_undo(&self) -> bool {
        self.current > 0
    }

    /// Is there a step to redo?
    pub fn can_redo(&self) -> bool {
        self.current < self.steps.len()
    }
}

#[cfg(test)]
mod tests;
