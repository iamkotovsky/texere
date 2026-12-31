//! Tracked selections: held outside the document, caught up with its
//! changes through the change log (ADR 22, 23).

use crate::selection::{Region, Selection};
use crate::text::{Bias, PieceTree, PositionError};

use super::{Document, LogError, Version};

/// A selection held by the caller, stamped with the [`Version`] of the
/// text it fits. Made by [`Document::track`], read through
/// [`Document::current`], which first catches it up with every patch
/// applied since: drawing it never shows stale positions. Commands,
/// undo and redo edit it through the document.
///
/// The selection is private, so it can't be read stale or changed into
/// one that doesn't fit.
#[derive(Debug, Clone)]
pub struct Tracked {
    pub(super) selection: Selection,
    pub(super) version: Version,
}

/// Every position of `region` in `text`, on a char boundary.
fn check(region: &Region, text: &PieceTree) -> Result<(), PositionError> {
    text.check_position(region.head)?;
    if !region.is_cursor() {
        text.check_position(region.anchor)?;
    }
    Ok(())
}

/// `region` with both ends on valid positions, its goal column kept.
fn clip(region: Region, text: &PieceTree) -> Region {
    Region {
        anchor: text.clip(region.anchor, Bias::Left),
        head: text.clip(region.head, Bias::Left),
        ..region
    }
}

impl Document {
    /// `selection` with every position snapped to a valid one: past the
    /// end → the end, inside a char → its start. Goal columns are kept,
    /// so saved selections come back whole; regions that collide after
    /// snapping merge. For positions from outside (a click, a saved
    /// session), before [`track`](Self::track).
    pub fn snap(&self, selection: Selection) -> Selection {
        selection.transform(|region| clip(region, &self.text))
    }

    /// Track `selection`: check it once (every position in the text, on
    /// a char boundary) and stamp it with the current version. From then
    /// on it is kept valid by catching up, never checked again. A
    /// position from outside, such as a click, is [snapped](Self::snap)
    /// first.
    pub fn track(&self, selection: Selection) -> Result<Tracked, PositionError> {
        selection.iter().try_for_each(|region| check(region, &self.text))?;
        Ok(Tracked { selection, version: self.version() })
    }

    /// The selection of `tracked` now: caught up, patch by patch, with
    /// every change since it was last seen, and stamped with the current
    /// version. Current already, this is one comparison.
    ///
    /// [`LogError::TooOld`] if it lags behind the change log, and
    /// [`LogError::OtherDocument`] if another document tracks it; either
    /// way it is left as it was, for the caller to discard or replace.
    pub fn current<'t>(&self, tracked: &'t mut Tracked) -> Result<&'t Selection, LogError> {
        self.catch_up(tracked)?;
        Ok(&tracked.selection)
    }

    /// Bring `tracked` to the current version, patch by patch.
    pub(super) fn catch_up(&self, tracked: &mut Tracked) -> Result<(), LogError> {
        let now = self.version();
        if tracked.version != now {
            for patch in self.log.since(tracked.version)? {
                tracked.selection = tracked.selection.map(patch).expect("a tracked selection fits the text it is stamped with");
            }
            tracked.version = now;
        }
        Ok(())
    }
}
