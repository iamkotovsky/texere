//! A transaction: one undo step, a change with its inverse and the
//! selection before and after it.

use super::selection_size;
use crate::change::{ApplyError, Patch, TextSource};
use crate::selection::Selection;

/// One undo step: a change to the document, the change that takes it
/// back, and where the selection was on either side.
///
/// ```text
///            patch, selection_after
/// before  ────────────────────────────▶  after
///         ◀────────────────────────────
///            inverse, selection_before
/// ```
///
/// Undo applies `inverse` and restores `selection_before`; redo applies
/// `patch` again and restores `selection_after`.
///
/// The inverse is computed once, when the transaction is made, from the
/// document *before* the change: a `Patch` only knows how many bytes it
/// deletes, and the deleted text exists only in the old document. From
/// then on the transaction carries all the text it needs (a `Patch`
/// owns its text), so nothing in it points into the text storage, and
/// `PieceTree::compact` can drop old buffers safely.
///
/// The selection after the change is stored, not computed by mapping
/// the ones before: a command may leave them anywhere (a paste can
/// select what it pasted).
///
/// The fields are private outside `history`, so that `inverse` always
/// undoes `patch`. Inside it, the open group (`group.rs`) composes a
/// step's patch and inverse in place, which keeps that true.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    pub(super) patch: Patch,
    pub(super) inverse: Patch,
    pub(super) selection_before: Selection,
    pub(super) selection_after: Selection,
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
        selection_before: Selection,
        selection_after: Selection,
    ) -> Result<Self, ApplyError> {
        let inverse = patch.invert(doc)?;
        Ok(Self {
            patch,
            inverse,
            selection_before,
            selection_after,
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

    /// The selection before the change, restored by undo.
    pub fn selection_before(&self) -> &Selection {
        &self.selection_before
    }

    /// The selection after the change, restored by redo.
    pub fn selection_after(&self) -> &Selection {
        &self.selection_after
    }

    /// Set the selection after the change: for the command engine, which
    /// knows them only when the command ends.
    pub(crate) fn set_selection_after(&mut self, selection: Selection) {
        self.selection_after = selection;
    }

    /// Roughly the bytes this step keeps: its own size plus the content
    /// of its patches and selections. What history's size limit counts.
    pub fn size(&self) -> usize {
        let selection = selection_size(&self.selection_before) + selection_size(&self.selection_after);
        std::mem::size_of::<Self>() + self.patch.size() + self.inverse.size() + selection
    }

    /// `self` followed by `next` as one transaction: one undo step for
    /// both, as when typing a word letter by letter.
    ///
    /// ```text
    /// patch     = self.patch ∘ next.patch        doc0 → doc1 → doc2
    /// inverse   = next.inverse ∘ self.inverse    doc2 → doc1 → doc0
    /// selection: before from self, after from next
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
            selection_before: self.selection_before.clone(),
            selection_after: next.selection_after.clone(),
        })
    }
}
