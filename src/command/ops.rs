//! Selection ops that don't scan: `collapse(…)`, and `Stay`.

use super::motion::Side;
use super::sealed::Sealed;
use super::{run_each, Command, Run, SelectionOp};
use crate::selection::Selection;
use crate::text::PieceTree;

/// A cursor at one end of the selection: `collapse(Start)` for the CUA
/// left arrow on a selection, `collapse(Head)` for vim's Esc in visual
/// mode.
pub fn collapse(side: Side) -> Collapse {
    Collapse(side)
}

/// The op [`collapse`] makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an op does nothing until it is run"]
pub struct Collapse(pub Side);

impl Sealed for Collapse {}

impl SelectionOp for Collapse {
    #[inline]
    fn apply(&self, _text: &PieceTree, selection: Selection) -> Selection {
        Selection::cursor(match self.0 {
            Side::Start => selection.start(),
            Side::End => selection.end(),
            Side::Head => selection.head,
            Side::Anchor => selection.anchor,
        })
    }
}

impl Command for Collapse {
    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}

/// The op that leaves every selection as it is: what
/// [`when`](SelectionOp::when) does where its guard doesn't hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stay;

impl Sealed for Stay {}

impl SelectionOp for Stay {
    #[inline]
    fn apply(&self, _text: &PieceTree, selection: Selection) -> Selection {
        selection
    }
}

impl Command for Stay {
    #[inline]
    fn run(&self, _cx: &mut Run<'_>) {}
}
