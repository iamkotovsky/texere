//! Char rules: how far a motion goes along the chars (`by`, `over`,
//! `until`, `through`), chained in order, repeated with `repeat`.

use super::heading::Direction;
use crate::command::sealed::Sealed;
use crate::text::Scanner;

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
    /// Only for [`Implicit`]: no rules written. A step for a direction
    /// (one char), nothing for a jump. Known per type, so the check
    /// compiles away.
    #[doc(hidden)]
    const IMPLICIT: bool = false;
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
    const IMPLICIT: bool = true;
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
    /// The rules with `N` added.
    type Output;
    #[doc(hidden)]
    fn add(self, next: N) -> Self::Output;
}

impl<N> AddRule<N> for Implicit {
    type Output = N;
    fn add(self, next: N) -> N {
        next
    }
}

/// `AddRule` for the rules written by hand: they chain.
macro_rules! chains {
    ($($ty:ident $(<$($p:ident),*>)?),*) => {$(
        impl<$($($p,)*)? N> AddRule<N> for $ty$(<$($p),*>)? {
            type Output = Chain<Self, N>;
            fn add(self, next: N) -> Chain<Self, N> {
                Chain(self, next)
            }
        }
    )*};
}
chains!(By, Over<P>, Until<P>, Through<P>, Chain<A, B>, Repeat<R>);

/// `repeat(n)`: the rules so far, `n` times, as one motion (vim `3w`).
/// Goes as far as it can, like `by`: a round that fails is undone and
/// ends the repeating, and only a failed first round fails the motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat<R>(pub R, pub usize);

impl<R> Sealed for Repeat<R> {}

impl<R: Rule> Rule for Repeat<R> {
    #[inline]
    fn apply<D: Direction>(&self, s: &mut Scanner<'_>) -> bool {
        for round in 0..self.1 {
            let before = s.clone();
            if !self.0.apply::<D>(s) {
                *s = before;
                return round > 0;
            }
        }
        true
    }
}
