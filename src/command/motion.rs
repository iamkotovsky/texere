//! Motions: `go(direction)` plus rules that move a [`Scanner`], and the
//! action that turns where it stopped into a new region.
//!
//! For each region a motion seeks a scanner at the head, applies its
//! rules in order (each moves the scanner on from where the last one
//! stopped, or fails), and places the region where it ended. If a
//! rule fails, the region stays as it was: all or nothing, and free,
//! because only the scanner moved.

mod action;
mod heading;
mod line;
mod rule;

pub use action::{Action, Extend, Move, On, Select, Side};
pub use heading::{
    Direction, Down, Heading, Left, LineEnd, LineStart, Right, ScanHeading, Steps, TextEnd, TextStart, Up,
};
pub use line::{LineRule, OrEnd};
pub use rule::{AddRule, By, Chain, Implicit, Over, Pattern, Repeat, Rule, Through, Until};

use crate::command::sealed::Sealed;
use crate::command::{run_each, Command, Run, SelectionOp};
use crate::selection::Region;
use crate::text::PieceTree;

/// How a heading travels with rules `R`: from `from`, with the goal
/// column if the motion starts at the head, to where it ends and the
/// goal to keep; `None` if a rule failed.
pub trait Travel<R>: Heading {
    #[doc(hidden)]
    fn travel(text: &PieceTree, rules: &R, from: usize, goal: Option<usize>) -> Option<(usize, Option<usize>)>;
}

/// Jump (if it does), then the rules in order on a scanner. Forgets the
/// goal column: moving sideways ends vertical movement.
///
/// `inline(always)`, as `PieceTree::scanner`: the per-cursor core of
/// every motion; left to the hint, LLVM kept it a call that returns
/// its result through memory (go left/right 40.7 → 47.8 ns per cursor).
impl<D: ScanHeading, R: Rule> Travel<R> for D {
    #[inline(always)]
    fn travel(text: &PieceTree, rules: &R, from: usize, _goal: Option<usize>) -> Option<(usize, Option<usize>)> {
        let at = D::jump(text, from);
        if D::JUMPS && R::IMPLICIT {
            return Some((at, None));
        }
        let mut scanner = text.scanner(at).expect("a jump lands on a char boundary");
        rules.apply::<D::Scan>(&mut scanner).then(|| (scanner.offset(), None))
    }
}

/// A motion: a direction, rules and an action.
///
/// Made by [`go`], then added to with [`by`](Self::by),
/// [`over`](Self::over), [`until`](Self::until),
/// [`through`](Self::through), and given an action with
/// [`extend`](Self::extend), [`select`](Self::select) or
/// [`on`](Self::on), anywhere among the rules. Its type spells what it
/// does (`Go<Right, Chain<Over<…>, Until<char>>, Move>`), so the
/// compiler builds one loop for it, as for an iterator chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a motion does nothing until it is run"]
pub struct Go<D, R = Implicit, A = Move> {
    direction: D,
    rules: R,
    action: A,
}

/// Start a motion in `direction`. Without rules it moves one char.
///
/// ```text
/// go(Right)                       one char right
/// go(Right).by(3)                 three chars
/// go(Right).over(char::is_whitespace)   past the whitespace ahead
/// go(Left).until('\n')            back to the start of the line
/// go(Right).through(')')          to just after the next ')'
/// go(Down)                        a line down, in the goal column
/// go(Up).by(10)                   ten lines up
/// go(LineEnd)                     the end of the line
/// go(LineStart).over(char::is_whitespace)   past the indentation
/// ```
pub fn go<D: Heading>(direction: D) -> Go<D> {
    Go { direction, rules: Implicit, action: Move }
}

/// Repetition, for the headings that step.
impl<D: Steps, R, A: Action> Go<D, R, A> {
    /// The motion so far (its rules), `n` times, as one motion: one seek,
    /// one action at the end. Rules may follow:
    /// `go(Right).over(word).repeat(3).over(blank)`. Compare
    /// [`times`](SelectionOp::times), which repeats a whole op.
    pub fn repeat(self, n: usize) -> Go<D, Repeat<R>, A> {
        Go { direction: self.direction, rules: Repeat(self.rules, n), action: self.action }
    }
}

impl<D: Heading, R, A: Action> Go<D, R, A> {
    /// Step `n` chars (or lines, going up or down), or as many as there
    /// are; fails only if it can't move at all.
    pub fn by(self, n: usize) -> Go<D, R::Output, A>
    where
        R: AddRule<By>,
    {
        self.with(By(n))
    }

    fn with<N>(self, next: N) -> Go<D, R::Output, A>
    where
        R: AddRule<N>,
    {
        Go { direction: self.direction, rules: self.rules.add(next), action: self.action }
    }
}

/// The char rules: for headings that scan chars, directions and targets
/// ([`ScanHeading`]); `go(Down).over(…)` doesn't compile.
impl<D: ScanHeading, R, A: Action> Go<D, R, A> {
    /// Step while the char ahead matches `pattern`.
    pub fn over<P: Pattern>(self, pattern: P) -> Go<D, R::Output, A>
    where
        R: AddRule<Over<P>>,
    {
        self.with(Over(pattern))
    }

    /// Step until the char ahead matches `pattern`, stopping before it;
    /// fails if there is none.
    pub fn until<P: Pattern>(self, pattern: P) -> Go<D, R::Output, A>
    where
        R: AddRule<Until<P>>,
    {
        self.with(Until(pattern))
    }

    /// As `until`, then over the match.
    pub fn through<P: Pattern>(self, pattern: P) -> Go<D, R::Output, A>
    where
        R: AddRule<Through<P>>,
    {
        self.with(Through(pattern))
    }
}

impl<D: Travel<R>, R, A: Action> SelectionOp for Go<D, R, A> {
    /// Where this motion takes one region in `text`.
    ///
    /// The goal column belongs to the head: a motion starting there
    /// reads it, and the new region keeps the one the motion returns
    /// if the head is where the motion ended (vertical motions return
    /// one, the others `None`, so they forget it).
    ///
    /// `#[inline(always)]`: it must land in the op's loop (`run_each`),
    /// or each region pays a call (1.56× the hand-written arrow keys
    /// without, see "Command budget" in docs/benchmarks.md).
    #[inline(always)]
    fn apply(&self, text: &PieceTree, region: Region) -> Region {
        let from = self.action.start(region);
        let goal = region.goal.filter(|_| from == region.head);
        let Some((to, goal)) = D::travel(text, &self.rules, from, goal) else {
            return region;
        };
        let mut new = self.action.place(region, from, to);
        // The goal is the head's: only a motion of the head gives one.
        // A motion of the anchor that happens to end on the head (which
        // then collapses onto it) aimed for the anchor's column.
        if from == region.head && new.head == to {
            new.goal = goal;
        }
        new
    }
}

impl<D: Heading, R> Go<D, R, Move> {
    /// Move the head, keep the anchor: Shift+arrows.
    pub fn extend(self) -> Go<D, R, Extend> {
        self.act(Extend)
    }

    /// Select what the motion goes over, from the head.
    pub fn select(self) -> Go<D, R, Select> {
        self.act(Select)
    }

    /// Move one end of the region: [`Start`](Side::Start),
    /// [`End`](Side::End) or [`Anchor`](Side::Anchor).
    pub fn on(self, side: Side) -> Go<D, R, On> {
        self.act(On(side))
    }

    /// The same motion with another action. Only from `Move`, so a
    /// motion can't be given two (`go(Right).extend().select()` doesn't
    /// compile).
    fn act<B: Action>(self, action: B) -> Go<D, R, B> {
        Go { direction: self.direction, rules: self.rules, action }
    }
}

impl<D, R, A> Sealed for Go<D, R, A> {}

impl<D: Travel<R>, R, A: Action> Command for Go<D, R, A> {
    fn edits(&self) -> bool {
        false
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}
