//! Undo/redo history: transactions holding a change, its inverse, and
//! the selection before and after it.

mod group;
mod transaction;

pub use transaction::Transaction;
pub(crate) use group::compose_all;

use group::OpenGroup;
use crate::selection::{Region, Regions};

use std::fmt;

/// Undo and redo: a linear list of transactions and a position in it.
///
/// ```text
/// steps:    [ A  B  C  D ]
///                  ▲
///               current = 2: A and B are done, C and D can be redone
/// ```
///
/// - `undo` steps back over B and returns it: the caller applies its
///   inverse and restores its selection before.
/// - `redo` steps forward over C and returns it: the caller applies its
///   patch and restores its selection after.
/// - `record` drops C and D (a new change after undo starts a new line
///   of history) and appends the new step.
///
/// History never touches the text itself: it hands out transactions,
/// and the document applies them.
///
/// One list and an index rather than an undo and a redo stack: undo and
/// redo only move the index, nothing moves between lists.
#[derive(Clone)]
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

/// A summary, not the steps: a history holds every change made, with
/// its text, and a document's `Debug` would print all of it.
///
/// ```text
/// History { steps: 1, current: 1, saved: Some(0), open_parts: 2, size: 451, limit: 67108864 }
/// ```
impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("steps", &self.steps.len())
            .field("current", &self.current)
            .field("saved", &self.saved)
            .field("open_parts", &self.open.as_ref().map_or(0, OpenGroup::part_count))
            .field("size", &self.size)
            .field("limit", &self.limit)
            .finish()
    }
}

/// The bytes `selection` keeps, as counted in history's size.
fn selection_size(selection: &Regions) -> usize {
    selection.len() * size_of::<Region>()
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

    /// Set the most bytes the steps may keep. The oldest steps are
    /// dropped at once until the rest fit, as after every change: the
    /// newest done step always stays, and so does anything undone.
    pub fn set_limit(&mut self, bytes: usize) {
        self.limit = bytes;
        self.trim();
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

    /// The step to undo, or `None` at the start of history. The caller
    /// applies its `inverse` and restores its `selection_before`.
    pub fn undo(&mut self) -> Option<&Transaction> {
        self.settle();
        self.current = self.current.checked_sub(1)?;
        Some(&self.steps[self.current])
    }

    /// The step to redo, or `None` if nothing was undone (or a change was
    /// recorded since). The caller applies its `patch` and restores its
    /// `selection_after`.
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
