//! Tracked values: selections held outside the document that catch up
//! with its changes through the change log (ADR 22).

use crate::change::Patch;
use crate::selection::{Selection, SelectionSet};
use crate::text::{PieceTree, PositionError};

use super::{Document, LogError, Version};

/// A value held by the caller, stamped with the [`Version`] of the text
/// it fits. Made by [`Document::track`], read through
/// [`Document::current`], which first catches it up with every patch
/// applied since: drawing it never shows stale positions.
///
/// The value is private, so it can't be read stale or changed into one
/// that doesn't fit.
#[derive(Debug, Clone)]
pub struct Tracked<T> {
    value: T,
    version: Version,
}

/// What can be tracked: [`Selection`] and [`SelectionSet`]. Sealed:
/// other values that hold positions (anchors, diagnostics) may come
/// later.
pub trait Trackable: sealed::Sealed + Sized {
    /// Every position in the text, on a char boundary.
    #[doc(hidden)]
    fn check(&self, text: &PieceTree) -> Result<(), PositionError>;

    /// The value after `patch`. `None` only if it reaches past the text
    /// `patch` was made for.
    #[doc(hidden)]
    fn map(&self, patch: &Patch) -> Option<Self>;
}

mod sealed {
    pub trait Sealed {}
}

impl sealed::Sealed for Selection {}
impl sealed::Sealed for SelectionSet {}

impl Trackable for Selection {
    fn check(&self, text: &PieceTree) -> Result<(), PositionError> {
        text.check_position(self.head)?;
        if !self.is_cursor() {
            text.check_position(self.anchor)?;
        }
        Ok(())
    }

    fn map(&self, patch: &Patch) -> Option<Self> {
        Selection::map(self, patch)
    }
}

impl Trackable for SelectionSet {
    fn check(&self, text: &PieceTree) -> Result<(), PositionError> {
        self.iter().try_for_each(|s| s.check(text))
    }

    fn map(&self, patch: &Patch) -> Option<Self> {
        SelectionSet::map(self, patch)
    }
}

impl Document {
    /// Track `value`: check it once (every position in the text, on a
    /// char boundary) and stamp it with the current version. From then
    /// on it is kept valid by catching up, never checked again. A
    /// position from outside, such as a click, is snapped first.
    pub fn track<T: Trackable>(&self, value: T) -> Result<Tracked<T>, PositionError> {
        value.check(&self.text)?;
        Ok(Tracked { value, version: self.version() })
    }

    /// The value of `tracked` now: caught up, patch by patch, with every
    /// change since it was last seen, and stamped with the current
    /// version. Current already, this is one comparison.
    ///
    /// [`LogError::TooOld`] if it lags behind the change log, and
    /// [`LogError::OtherDocument`] if another document tracks it; either
    /// way it is left as it was, for the caller to discard or replace.
    pub fn current<'t, T: Trackable>(&self, tracked: &'t mut Tracked<T>) -> Result<&'t T, LogError> {
        let now = self.version();
        if tracked.version != now {
            for patch in self.log.since(tracked.version)? {
                tracked.value = tracked.value.map(patch).expect("a tracked value fits the text it is stamped with");
            }
            tracked.version = now;
        }
        Ok(&tracked.value)
    }
}
