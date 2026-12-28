//! Motions: `go(direction)` plus rules that move a [`Scanner`], and the
//! action that turns where it stopped into a new selection.
//!
//! For each selection a motion seeks a scanner at the head, applies its
//! rules in order (each moves the scanner on from where the last one
//! stopped, or fails), and places the selection where it ended. If a
//! rule fails, the selection stays as it was: all or nothing, and free,
//! because only the scanner moved.

use super::sealed::Sealed;
use super::{Command, Run};
use crate::selection::Selection;
use crate::text::{PieceTree, Scanner};

/// A direction to scan in: [`Right`] (toward the end of the text) or
/// [`Left`]. A type, not a value, so the per-char loops are compiled
/// for one direction each, without a branch on it.
pub trait Direction: Sealed + Copy {
    /// The char ahead in this direction, without moving.
    #[doc(hidden)]
    fn peek(s: &mut Scanner<'_>) -> Option<char>;
    /// Step over the char ahead in this direction.
    #[doc(hidden)]
    fn step(s: &mut Scanner<'_>) -> Option<char>;
}

/// Toward the end of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Right;

/// Toward the start of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left;

impl Sealed for Right {}
impl Sealed for Left {}

impl Direction for Right {
    #[inline]
    fn peek(s: &mut Scanner<'_>) -> Option<char> {
        s.peek()
    }
    #[inline]
    fn step(s: &mut Scanner<'_>) -> Option<char> {
        s.next()
    }
}

impl Direction for Left {
    #[inline]
    fn peek(s: &mut Scanner<'_>) -> Option<char> {
        s.peek_back()
    }
    #[inline]
    fn step(s: &mut Scanner<'_>) -> Option<char> {
        s.prev()
    }
}

/// What a rule looks for: a char (`until('\n')`) or any
/// `Fn(char) -> bool` (`over(char::is_whitespace)`).
pub trait Pattern {
    /// Does `c` match?
    fn matches(&self, c: char) -> bool;
}

impl Pattern for char {
    #[inline]
    fn matches(&self, c: char) -> bool {
        *self == c
    }
}

impl<F: Fn(char) -> bool> Pattern for F {
    #[inline]
    fn matches(&self, c: char) -> bool {
        self(c)
    }
}

/// One instruction that moves a scanner, in the motion's direction.
/// Returns `false` if it failed; the motion then leaves the selection
/// where it was.
pub trait Rule: Sealed {
    #[doc(hidden)]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool;
}

/// The rules of a motion with none written: one char, as `by(1)`.
/// Replaced, not followed, by the first rule written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Implicit;

/// `by(n)`: step `n` chars, or as many as there are. Fails only if it
/// could not move at all (at the edge of the text), so an arrow at the
/// end does nothing and vim's `5l` near the end goes as far as it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct By(pub usize);

/// `over(p)`: step while the char ahead matches. Never fails: skipping
/// nothing is fine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Over<P>(pub P);

/// `until(p)`: step until the char ahead matches, stopping before it.
/// Fails if the text ends first. Already before a match, it doesn't move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Until<P>(pub P);

/// `through(p)`: as `until(p)`, then over the match too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Through<P>(pub P);

/// Two rules, one after the other: what writing a second rule makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain<A, B>(pub A, pub B);

impl Rule for Implicit {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        By(1).apply::<D>(s)
    }
}

impl Rule for By {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        let mut moved = 0;
        while moved < self.0 && D::step(s).is_some() {
            moved += 1;
        }
        moved > 0 || self.0 == 0
    }
}

impl<P: Pattern> Rule for Over<P> {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        while D::peek(s).is_some_and(|c| self.0.matches(c)) {
            D::step(s);
        }
        true
    }
}

impl<P: Pattern> Rule for Until<P> {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        until::<D>(&self.0, s)
    }
}

impl<P: Pattern> Rule for Through<P> {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        until::<D>(&self.0, s) && D::step(s).is_some()
    }
}

/// Step until the char ahead matches `pattern`; `false` if the text
/// ends first. Shared by `until` and `through`.
#[inline]
fn until<D: Direction>(pattern: &impl Pattern, s: &mut Scanner<'_>) -> bool {
    loop {
        match D::peek(s) {
            None => return false,
            Some(c) if pattern.matches(c) => return true,
            Some(_) => {
                D::step(s);
            }
        }
    }
}

impl<A: Rule, B: Rule> Rule for Chain<A, B> {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        self.0.apply::<D>(s) && self.1.apply::<D>(s)
    }
}

impl Sealed for Implicit {}
impl Sealed for By {}
impl<P> Sealed for Over<P> {}
impl<P> Sealed for Until<P> {}
impl<P> Sealed for Through<P> {}
impl<A, B> Sealed for Chain<A, B> {}

/// The rules a motion has after one more is written: the first replaces
/// [`Implicit`], the next ones follow in a [`Chain`].
pub trait AddRule<N> {
    type Output: Rule;
    fn add(self, next: N) -> Self::Output;
}

impl<N: Rule> AddRule<N> for Implicit {
    type Output = N;
    fn add(self, next: N) -> N {
        next
    }
}

/// `AddRule` for the rules written by hand: they chain.
macro_rules! chains {
    ($($ty:ident $(<$($p:ident),*>)?),*) => {$(
        impl<$($($p,)*)? N: Rule> AddRule<N> for $ty$(<$($p),*>)?
        where
            $ty$(<$($p),*>)?: Rule,
        {
            type Output = Chain<Self, N>;
            fn add(self, next: N) -> Chain<Self, N> {
                Chain(self, next)
            }
        }
    )*};
}
chains!(By, Over<P>, Until<P>, Through<P>, Chain<A, B>);

/// What a motion does with the selection once it knows where it ended.
/// Only [`Move`] for now; `extend`, `select` and `on(…)` come next.
pub trait Action: Sealed {
    /// The new selection, from the old one, where the motion started
    /// (`from`) and where it ended (`to`).
    #[doc(hidden)]
    fn place(&self, old: Selection, from: usize, to: usize) -> Selection;
}

/// The default action: the selection becomes a cursor where the motion
/// ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move;

impl Sealed for Move {}

impl Action for Move {
    #[inline]
    fn place(&self, _old: Selection, _from: usize, to: usize) -> Selection {
        Selection::cursor(to)
    }
}

/// A motion: a direction, rules and an action. Made by [`go`], then
/// added to with [`by`](Self::by), [`over`](Self::over),
/// [`until`](Self::until), [`through`](Self::through). Its type spells
/// what it does (`Go<Right, Chain<Over<…>, Until<char>>, Move>`), so the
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
/// ```
pub fn go<D: Direction>(direction: D) -> Go<D> {
    Go { direction, rules: Implicit, action: Move }
}

impl<D: Direction, R: Rule, A: Action> Go<D, R, A> {
    /// Step `n` chars, or as many as there are; fails only at the edge.
    pub fn by(self, n: usize) -> Go<D, R::Output, A>
    where
        R: AddRule<By>,
    {
        self.with(By(n))
    }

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

    fn with<N>(self, next: N) -> Go<D, R::Output, A>
    where
        R: AddRule<N>,
    {
        Go { direction: self.direction, rules: self.rules.add(next), action: self.action }
    }

    /// Where this motion takes one selection in `text`.
    /// `#[inline]` with `run` and `SelectionSet::transform`: compiled in
    /// the caller's crate, these must land in one codegen unit, or each
    /// cursor pays calls between them (1.56× the arrow keys without).
    #[inline]
    fn apply(&self, text: &PieceTree, selection: Selection) -> Selection {
        let from = selection.head;
        let mut scanner = text.scanner(from).expect("selections fit the text");
        if !self.rules.apply::<D>(&mut scanner) {
            return selection;
        }
        self.action.place(selection, from, scanner.offset())
    }
}

impl<D, R, A> Sealed for Go<D, R, A> {}

impl<D: Direction, R: Rule, A: Action> Command for Go<D, R, A> {
    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        let text = cx.text;
        *cx.selections = cx.selections.transform(|s| self.apply(text, s));
    }
}
