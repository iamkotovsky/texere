//! Actions: what a motion makes of the region where it stopped.

use crate::command::sealed::Sealed;
use crate::selection::Region;

/// What a motion does with the region once it knows where it ended:
/// [`Move`] (the default), [`Extend`], [`Select`], [`On`]. Set with
/// [`Go::extend`](super::Go::extend), [`Go::select`](super::Go::select),
/// [`Go::on`](super::Go::on); a motion has one.
///
/// ```compile_fail
/// use texere::command::{go, Right};
/// let _ = go(Right).extend().select(); // a second action: no such method
/// ```
///
/// Jumps can't repeat (they would land where the first did):
///
/// ```compile_fail
/// use texere::command::{go, LineStart};
/// let _ = go(LineStart).repeat(2); // no such method for targets
/// ```
///
/// Lines have no char rules either:
///
/// ```compile_fail
/// use texere::command::{go, Down};
/// let _ = go(Down).over(' '); // no such method for Up and Down
/// ```
pub trait Action: Sealed {
    /// Where the motion starts in `region`.
    #[doc(hidden)]
    fn start(&self, region: Region) -> usize;
    /// The new region, from the old one, where the motion started
    /// (`from`) and where it ended (`to`). Every action forgets the goal
    /// column: moving sideways ends vertical movement.
    #[doc(hidden)]
    fn place(&self, old: Region, from: usize, to: usize) -> Region;
}

/// The default action: from the head, the region becomes a cursor
/// where the motion ended.
///
/// A selection doesn't collapse to one of its ends first: an editor
/// that wants that composes it (the CUA left arrow:
/// `go(Left).when(is_cursor).otherwise(collapse(Start))`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move;

/// `.extend()`: the head moves, the anchor stays (Shift+arrows, vim
/// visual mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extend;

/// `.select()`: select what the motion went over, from the head to
/// where it ended; the old anchor is dropped (helix `w`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Select;

/// `.on(side)`: move one end of the region, the other stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct On(pub Side);

/// The end of a region that [`On`] moves.
///
/// `Start` and `End` are the left and right ends, whichever of anchor
/// and head they are, and keep that role: in a backward region
/// `Start` moves the head. They never cross: an end pushed past the
/// other collapses the region there. `Head` moves the head, the same
/// as [`Extend`] (which is the name to use); `Anchor` may pass the head,
/// which turns the region around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The left end, in text order.
    Start,
    /// The right end, in text order.
    End,
    /// The end that moves: where the cursor is drawn.
    Head,
    /// The end that stays when the head moves.
    Anchor,
}

impl Side {
    /// The offset of this end of `region`.
    #[inline]
    pub(crate) fn of(self, region: Region) -> usize {
        match self {
            Side::Start => region.start(),
            Side::End => region.end(),
            Side::Head => region.head,
            Side::Anchor => region.anchor,
        }
    }
}

impl Sealed for Move {}
impl Sealed for Extend {}
impl Sealed for Select {}
impl Sealed for On {}

impl Action for Move {
    #[inline]
    fn start(&self, region: Region) -> usize {
        region.head
    }
    #[inline]
    fn place(&self, _old: Region, _from: usize, to: usize) -> Region {
        Region::cursor(to)
    }
}

impl Action for Extend {
    #[inline]
    fn start(&self, region: Region) -> usize {
        region.head
    }
    #[inline]
    fn place(&self, old: Region, _from: usize, to: usize) -> Region {
        Region::new(old.anchor, to)
    }
}

impl Action for Select {
    #[inline]
    fn start(&self, region: Region) -> usize {
        region.head
    }
    #[inline]
    fn place(&self, _old: Region, from: usize, to: usize) -> Region {
        Region::new(from, to)
    }
}

impl Action for On {
    #[inline]
    fn start(&self, region: Region) -> usize {
        self.0.of(region)
    }
    #[inline]
    fn place(&self, old: Region, _from: usize, to: usize) -> Region {
        // In a cursor both ends are the same: the anchor counts as the
        // start, the head as the end.
        let forward = old.anchor <= old.head;
        match self.0 {
            Side::Head => Region::new(old.anchor, to),
            Side::Anchor => Region::new(to, old.head),
            Side::Start if to >= old.end() => Region::cursor(old.end()),
            Side::End if to <= old.start() => Region::cursor(old.start()),
            Side::Start if forward => Region::new(to, old.head),
            Side::Start => Region::new(old.anchor, to),
            Side::End if forward => Region::new(old.anchor, to),
            Side::End => Region::new(to, old.head),
        }
    }
}
