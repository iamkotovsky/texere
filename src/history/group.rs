//! The open group: changes joined to the last step, composed into it
//! lazily, once, in a balanced fold.

use super::{selection_size, History, Transaction};
use crate::change::Patch;
use crate::selection::Regions;

/// Changes joined to the last step, waiting to be composed into it. Only
/// what the composed step needs: each part's patch and inverse, and the
/// selection after the latest (the ones in between are never seen
/// again; with many cursors, keeping a selection per keystroke would cost far
/// more than the text).
#[derive(Debug, Clone)]
pub(super) struct OpenGroup {
    /// `(patch, inverse)` of each joined change, in order.
    parts: Vec<(Patch, Patch)>,
    selection_after: Regions,
    /// The text's length after the latest part: what the next part must
    /// start from.
    len_after: usize,
    /// The bytes it keeps, counted in `History::size`.
    pub(super) size: usize,
}

impl OpenGroup {
    /// How many changes were joined and wait to be composed.
    pub(super) fn part_count(&self) -> usize {
        self.parts.len()
    }
}

/// `patches` composed in order, `p0 ∘ p1 ∘ …`, as a balanced fold:
/// neighbours in pairs, then the pairs, `log₂ n` levels.
pub(crate) fn compose_all(mut patches: Vec<Patch>) -> Patch {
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

impl History {
    /// Compose the open group into the last step, if there is one: once,
    /// when the step is needed whole (a new step, undo, a save).
    ///
    /// A balanced fold (pairs, then pairs of pairs), not one part after
    /// another: folding in order would copy the growing step for every
    /// part, quadratic again; balanced, each level copies everything
    /// once, O(size · log parts). Composition is associative and patches
    /// are canonical, so the step is the same either way.
    #[inline]
    pub(super) fn settle(&mut self) {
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
        last.selection_after = open.selection_after;
        self.size = self.size - old - open.size + last.size();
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
    /// - the change continues the last step: its selection before is
    ///   the last step's selection after, so the cursor did not move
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
                Some(open) => (&open.selection_after, open.len_after),
                None => (last.selection_after(), last.patch().len_after()),
            };
            if after == transaction.selection_before() && len == transaction.patch().len_before() {
                let Transaction { patch, inverse, selection_after, .. } = transaction;
                let open = self.open.get_or_insert_with(|| OpenGroup {
                    parts: Vec::new(),
                    // Empty, so it counts for nothing: the first part's
                    // selection replaces it below.
                    selection_after: Regions::placeholder(),
                    len_after: 0,
                    size: 0,
                });
                let old = open.size;
                // The old selection is part of `open.size`: add first, then
                // take them out, so this can't underflow.
                open.size = open.size + patch.size() + inverse.size() + selection_size(&selection_after)
                    - selection_size(&open.selection_after);
                open.len_after = patch.len_after();
                open.parts.push((patch, inverse));
                open.selection_after = selection_after;
                self.size = self.size - old + open.size;
                self.trim();
                return true;
            }
        }
        self.record(transaction);
        false
    }
}
