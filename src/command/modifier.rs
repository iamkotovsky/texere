//! Modifiers: ops around ops that change when they apply, per
//! region. `when` checks before the op, `fallback` after it.

use super::ops::Stay;
use super::sealed::Sealed;
use super::{run_each, Command, Run, SelectionOp};
use crate::selection::Region;
use crate::text::PieceTree;

/// A test on one region, for [`when`](SelectionOp::when): any
/// `Fn(&Region) -> bool`, such as [`is_cursor`] and [`is_selection`].
pub trait Guard {
    /// Does it hold for `region`?
    fn holds(&self, region: &Region) -> bool;
}

impl<F: Fn(&Region) -> bool> Guard for F {
    #[inline]
    fn holds(&self, region: &Region) -> bool {
        self(region)
    }
}

/// Is it a cursor (nothing selected)?
#[inline]
pub fn is_cursor(region: &Region) -> bool {
    region.is_cursor()
}

/// Is something selected?
#[inline]
pub fn is_selection(region: &Region) -> bool {
    !region.is_cursor()
}

/// `op.when(guard)`, and `.otherwise(other)`: `op` where `guard` holds,
/// `other` elsewhere ([`Stay`], leave it, unless `otherwise` says).
/// The guard is checked once per region, before either runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an op does nothing until it is run"]
pub struct When<A, G, B = Stay> {
    op: A,
    guard: G,
    otherwise: B,
}

impl<A, G> When<A, G> {
    pub(super) fn new(op: A, guard: G) -> Self {
        When { op, guard, otherwise: Stay }
    }

    /// The op for the regions where the guard doesn't hold. Only
    /// once, right after `when`.
    pub fn otherwise<B: SelectionOp>(self, otherwise: B) -> When<A, G, B> {
        When { op: self.op, guard: self.guard, otherwise }
    }
}

impl<A, G, B> Sealed for When<A, G, B> {}

impl<A: SelectionOp, G: Guard, B: SelectionOp> SelectionOp for When<A, G, B> {
    #[inline]
    fn apply(&self, text: &PieceTree, region: Region) -> Region {
        if self.guard.holds(&region) {
            self.op.apply(text, region)
        } else {
            self.otherwise.apply(text, region)
        }
    }
}

impl<A: SelectionOp, G: Guard, B: SelectionOp> Command for When<A, G, B> {
    fn edits(&self) -> bool {
        false
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}

/// `op.fallback(other)`: `op`, and where it left a region where it
/// was, `other` on the region as it was (smart Home:
/// `go(LineStart).over(blank).fallback(go(LineStart))`).
///
/// "Where it was" is the same anchor and head. The goal column doesn't
/// count: it is memory for vertical moves, and a motion that lands
/// where the cursor is but forgets the goal hasn't moved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an op does nothing until it is run"]
pub struct Fallback<A, B> {
    op: A,
    fallback: B,
}

impl<A, B> Fallback<A, B> {
    pub(super) fn new(op: A, fallback: B) -> Self {
        Fallback { op, fallback }
    }
}

impl<A, B> Sealed for Fallback<A, B> {}

impl<A: SelectionOp, B: SelectionOp> SelectionOp for Fallback<A, B> {
    #[inline]
    fn apply(&self, text: &PieceTree, region: Region) -> Region {
        let new = self.op.apply(text, region);
        if new.anchor == region.anchor && new.head == region.head {
            self.fallback.apply(text, region)
        } else {
            new
        }
    }
}

impl<A: SelectionOp, B: SelectionOp> Command for Fallback<A, B> {
    fn edits(&self) -> bool {
        false
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}

/// `op.times(n)`: the whole op `n` times on each region.
///
/// Each time on the last result: `n` presses of a key as one command,
/// such as `go(Down).fallback(go(TextEnd)).times(3)`. Compare
/// [`repeat`](super::Go::repeat), which repeats a motion inside it: on
/// `go(Right).select()`, `times(3)` selects the third char alone, where
/// `go(Right).repeat(3).select()` selects all three.
///
/// The regions are merged once, after all rounds: what one key press
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an op does nothing until it is run"]
pub struct Times<A> {
    op: A,
    n: usize,
}

impl<A> Times<A> {
    pub(super) fn new(op: A, n: usize) -> Self {
        Times { op, n }
    }
}

impl<A> Sealed for Times<A> {}

impl<A: SelectionOp> SelectionOp for Times<A> {
    #[inline]
    fn apply(&self, text: &PieceTree, region: Region) -> Region {
        (0..self.n).fold(region, |s, _| self.op.apply(text, s))
    }
}

impl<A: SelectionOp> Command for Times<A> {
    fn edits(&self) -> bool {
        false
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}
