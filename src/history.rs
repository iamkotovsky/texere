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

    /// Set the selections after the change: for the command engine, which
    /// knows them only when the command ends.
    pub(crate) fn set_selections_after(&mut self, selections: SelectionSet) {
        self.selections_after = selections;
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
    /// Roughly the bytes this step keeps: its own size plus the content
    /// of its patches and selections. What history's size limit counts.
    pub fn size(&self) -> usize {
        let selections = (self.selections_before.len() + self.selections_after.len())
            * std::mem::size_of::<crate::selection::Selection>();
        std::mem::size_of::<Self>() + self.patch.size() + self.inverse.size() + selections
    }

    pub fn merge(&self, next: &Self) -> Result<Self, ApplyError> {
        Ok(Self {
            patch: self.patch.compose(&next.patch)?,
            inverse: next.inverse.compose(&self.inverse)?,
            selections_before: self.selections_before.clone(),
            selections_after: next.selections_after.clone(),
        })
    }
}

/// Changes joined to the last step, waiting to be composed into it. Only
/// what the composed step needs: each part's patch and inverse, and the
/// selections after the latest (the ones in between are never seen
/// again; with many cursors, keeping a set per keystroke would cost far
/// more than the text).
#[derive(Debug, Clone)]
struct OpenGroup {
    /// `(patch, inverse)` of each joined change, in order.
    parts: Vec<(Patch, Patch)>,
    selections_after: SelectionSet,
    /// The text's length after the latest part: what the next part must
    /// start from.
    len_after: usize,
    /// The bytes it keeps, counted in `History::size`.
    size: usize,
}

/// `patches` composed in order, `p0 ∘ p1 ∘ …`, as a balanced fold:
/// neighbours in pairs, then the pairs, `log₂ n` levels.
fn compose_all(mut patches: Vec<Patch>) -> Patch {
    while patches.len() > 1 {
        let mut next = Vec::with_capacity(patches.len().div_ceil(2));
        let mut pairs = patches.into_iter();
        while let Some(a) = pairs.next() {
            next.push(match pairs.next() {
                Some(b) => a.compose(&b).expect("joined parts continue each other"),
                None => a,
            });
        }
        patches = next;
    }
    patches.pop().expect("at least one patch")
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
    /// Changes joined to the last step (`record_merged`) and not yet
    /// composed into it: joining is a push, and the parts are composed
    /// once, when the step is needed whole (see `settle`).
    open: Option<OpenGroup>,
    /// The number of steps done: `steps[..current]` are done,
    /// `steps[current..]` are undone and can be redone.
    current: usize,
    /// The value of `current` when the text was last saved, or `None`
    /// if no point in history has the saved text any more.
    saved: Option<usize>,
    /// The sum of the steps' sizes ([`Transaction::size`]).
    size: usize,
    /// Above this many bytes, the oldest steps are dropped.
    limit: usize,
}

/// The default size limit: 64 MiB of steps.
pub const DEFAULT_LIMIT: usize = 64 << 20;

impl Default for History {
    /// An empty history whose start is saved: a document just opened (or
    /// just created) has nothing to save.
    fn default() -> Self {
        Self { steps: Vec::new(), open: None, current: 0, saved: Some(0), size: 0, limit: DEFAULT_LIMIT }
    }
}

impl History {
    /// An empty history: nothing to undo or redo.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes the steps keep, roughly ([`Transaction::size`]).
    pub fn size(&self) -> usize {
        self.size
    }

    /// The most bytes the steps may keep ([`DEFAULT_LIMIT`] unless set).
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Set the most bytes the steps may keep. Applies from the next
    /// change: the oldest steps are dropped then, until the rest fit.
    pub fn set_limit(&mut self, bytes: usize) {
        self.limit = bytes;
    }

    /// Record a change that was just applied. Steps undone before it are
    /// dropped: redo can't bring them back after a new change.
    pub fn record(&mut self, transaction: Transaction) {
        self.settle();
        if self.saved > Some(self.current) {
            self.saved = None; // the saved text was in the steps dropped
        }
        let dropped: usize = self.steps.drain(self.current..).map(|step| step.size()).sum();
        self.size = self.size - dropped + transaction.size();
        self.steps.push(transaction);
        self.current += 1;
        self.trim();
    }

    /// Drop the oldest steps until the rest fit the limit, but keep the
    /// newest one: the change just made can always be undone, however
    /// big. Only done steps are dropped (redo replays steps in order);
    /// right after recording, that is all of them.
    ///
    /// The indices shift down by the number dropped, the saved one too;
    /// if the saved text was before the first step kept, it is gone.
    /// Compose the open group into the last step, if there is one: once,
    /// when the step is needed whole (a new step, undo, a save).
    ///
    /// A balanced fold (pairs, then pairs of pairs), not one part after
    /// another: folding in order would copy the growing step for every
    /// part, quadratic again; balanced, each level copies everything
    /// once, O(size · log parts). Composition is associative and patches
    /// are canonical, so the step is the same either way.
    #[inline]
    fn settle(&mut self) {
        if let Some(open) = self.open.take() {
            self.compose_open(open);
        }
    }

    /// `settle`'s work, out of line: most calls find no open group.
    #[inline(never)]
    fn compose_open(&mut self, open: OpenGroup) {
        let last = self.steps.last_mut().expect("an open group follows a step");
        let old = last.size();
        let (patches, inverses): (Vec<Patch>, Vec<Patch>) = open.parts.into_iter().unzip();
        let patch = compose_all(std::iter::once(std::mem::take(&mut last.patch)).chain(patches).collect());
        // The inverses in reverse: the last change is undone first.
        let inverse = compose_all(inverses.into_iter().rev().chain([std::mem::take(&mut last.inverse)]).collect());
        last.patch = patch;
        last.inverse = inverse;
        last.selections_after = open.selections_after;
        self.size = self.size - old - open.size + last.size();
    }

    fn trim(&mut self) {
        let mut drop = 0;
        let mut size = self.size;
        while size > self.limit && drop + 1 < self.steps.len().min(self.current + 1) {
            size -= self.steps[drop].size();
            drop += 1;
        }
        if drop > 0 {
            self.steps.drain(..drop);
            self.size = size;
            self.current -= drop;
            self.saved = self.saved.and_then(|saved| saved.checked_sub(drop));
        }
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
    /// - the two fit together: the change starts from the text the step
    ///   leaves.
    ///
    /// ```text
    /// type "a", "b", "c" (merged)     steps: ["abc"]
    /// click elsewhere, type "x"       steps: ["abc", "x"]
    /// ```
    ///
    /// Merging is O(1): the change joins the step's open group, composed
    /// into it once, when the step is needed whole (a new step, undo, a
    /// save). So a group may be as long as the caller likes, a whole vim
    /// insert session.
    pub fn record_merged(&mut self, transaction: Transaction) -> bool {
        if !self.can_redo()
            && self.saved != Some(self.current)
            && let Some(last) = self.steps.last()
        {
            let (after, len) = match &self.open {
                Some(open) => (&open.selections_after, open.len_after),
                None => (last.selections_after(), last.patch().len_after()),
            };
            if after == transaction.selections_before() && len == transaction.patch().len_before() {
                let Transaction { patch, inverse, selections_after, .. } = transaction;
                let open = self.open.get_or_insert_with(|| OpenGroup {
                    parts: Vec::new(),
                    selections_after: SelectionSet::default(),
                    len_after: 0,
                    size: 0,
                });
                let selections = selections_after.len() * size_of::<crate::selection::Selection>();
                let old = open.size;
                // The old selections are part of `open.size`: add first, then
                // take them out, so this can't underflow.
                open.size = open.size + patch.size() + inverse.size() + selections
                    - open.selections_after.len() * size_of::<crate::selection::Selection>();
                open.len_after = patch.len_after();
                open.parts.push((patch, inverse));
                open.selections_after = selections_after;
                self.size = self.size - old + open.size;
                self.trim();
                return true;
            }
        }
        self.record(transaction);
        false
    }

    /// The step to undo, or `None` at the start of history. The caller
    /// applies its `inverse` and restores its `selections_before`.
    pub fn undo(&mut self) -> Option<&Transaction> {
        self.settle();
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
        self.settle();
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
