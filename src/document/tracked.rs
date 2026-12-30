//! Tracked values: selections held outside the document that catch up
//! with its changes through the change log (ADR 22).

use crate::change::Patch;
use crate::selection::{Selection, SelectionSet};
use crate::text::{Bias, PieceTree, PositionError};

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
    pub(super) value: T,
    pub(super) version: Version,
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

    /// The value with every position snapped to a valid one (past the
    /// end → the end, inside a char → its start), goal columns kept.
    #[doc(hidden)]
    fn clip(&self, text: &PieceTree) -> Self;

    /// Run `f`, the engine, on the value as a set.
    #[doc(hidden)]
    fn with_set<R>(&mut self, f: impl FnOnce(&mut SelectionSet) -> R) -> R;

    /// Take the selections of an undo step: a set takes them all, a
    /// single selection the primary.
    #[doc(hidden)]
    fn restore(&mut self, selections: &SelectionSet);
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

    fn clip(&self, text: &PieceTree) -> Self {
        Selection {
            anchor: text.clip(self.anchor, Bias::Left),
            head: text.clip(self.head, Bias::Left),
            ..*self
        }
    }

    // A set of one, for now: the engine runs on sets only.
    fn with_set<R>(&mut self, f: impl FnOnce(&mut SelectionSet) -> R) -> R {
        let mut set = SelectionSet::single(*self);
        let result = f(&mut set);
        *self = set.primary();
        result
    }

    fn restore(&mut self, selections: &SelectionSet) {
        *self = selections.primary();
    }
}

impl Trackable for SelectionSet {
    fn check(&self, text: &PieceTree) -> Result<(), PositionError> {
        self.iter().try_for_each(|s| s.check(text))
    }

    fn map(&self, patch: &Patch) -> Option<Self> {
        SelectionSet::map(self, patch)
    }

    fn clip(&self, text: &PieceTree) -> Self {
        self.transform(|s| s.clip(text))
    }

    fn with_set<R>(&mut self, f: impl FnOnce(&mut SelectionSet) -> R) -> R {
        f(self)
    }

    fn restore(&mut self, selections: &SelectionSet) {
        self.clone_from(selections);
    }
}

impl Document {
    /// Track `value`: check it once (every position in the text, on a
    /// char boundary) and stamp it with the current version. From then
    /// on it is kept valid by catching up, never checked again. A
    /// position from outside, such as a click, is snapped first.
    /// `value` with every position snapped to a valid one: past the end
    /// → the end, inside a char → its start. Goal columns are kept, so
    /// saved selections come back whole; selections of a set that
    /// collide after snapping merge. For positions from outside (a click,
    /// a saved session), before [`track`](Self::track).
    pub fn snap<T: Trackable>(&self, value: T) -> T {
        value.clip(&self.text)
    }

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
        self.catch_up(tracked)?;
        Ok(&tracked.value)
    }

    /// Bring `tracked` to the current version, patch by patch.
    pub(super) fn catch_up<T: Trackable>(&self, tracked: &mut Tracked<T>) -> Result<(), LogError> {
        let now = self.version();
        if tracked.version != now {
            for patch in self.log.since(tracked.version)? {
                tracked.value = tracked.value.map(patch).expect("a tracked value fits the text it is stamped with");
            }
            tracked.version = now;
        }
        Ok(())
    }
}
