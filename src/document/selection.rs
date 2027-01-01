//! Selections: held by the caller, kept valid by the document, caught
//! up with its changes through the change log (ADR 22, 23).

use crate::selection::{Region, Regions};
use crate::text::{Bias, PieceTree, PositionError};

use super::{Document, LogError, Version};

/// The selection of a view, a plugin, a search: what the caller holds
/// and runs commands on, kept valid by the document. Made by
/// [`Document::track`], read through [`Document::current`], which first
/// catches it up with every patch applied since: drawing it never shows
/// stale positions. Commands, undo and redo edit it through the
/// document.
///
/// Its [`Regions`] are stamped with the [`Version`] of the text they
/// fit, and private, so they can't be read stale or changed into ones
/// that don't fit.
#[derive(Debug, Clone)]
pub struct Selection {
    pub(super) regions: Regions,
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
    /// `regions` with every position snapped to a valid one: past the
    /// end → the end, inside a char → its start. Goal columns are kept,
    /// so saved selections come back whole; regions that collide after
    /// snapping merge. For positions from outside (a click, a saved
    /// session), before [`track`](Self::track).
    pub fn snap(&self, regions: Regions) -> Regions {
        regions.transform(|region| clip(region, &self.text))
    }

    /// `regions` as a selection: checked once (every position in the
    /// text, on a char boundary) and stamped with the current version.
    /// From then on it is kept valid by catching up, never checked again. A
    /// position from outside, such as a click, is [snapped](Self::snap)
    /// first.
    pub fn track(&self, regions: Regions) -> Result<Selection, PositionError> {
        regions.iter().try_for_each(|region| check(region, &self.text))?;
        Ok(Selection { regions, version: self.version() })
    }

    /// The selection of `tracked` now: caught up, patch by patch, with
    /// every change since it was last seen, and stamped with the current
    /// version. Current already, this is one comparison.
    ///
    /// [`LogError::TooOld`] if it lags behind the change log, and
    /// [`LogError::OtherDocument`] if another document tracks it; either
    /// way it is left as it was, for the caller to discard or replace.
    pub fn current<'t>(&self, tracked: &'t mut Selection) -> Result<&'t Regions, LogError> {
        self.catch_up(tracked)?;
        Ok(&tracked.regions)
    }

    /// Bring `tracked` to the current version, patch by patch.
    pub(super) fn catch_up(&self, tracked: &mut Selection) -> Result<(), LogError> {
        let now = self.version();
        if tracked.version != now {
            for patch in self.log.since(tracked.version)? {
                tracked.regions.map_in_place(patch).expect("a tracked selection fits the text it is stamped with");
            }
            tracked.version = now;
        }
        Ok(())
    }
}
