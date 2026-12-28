//! Motions: `go(direction)` plus rules that move a [`Scanner`], and the
//! action that turns where it stopped into a new selection.
//!
//! For each selection a motion seeks a scanner at the head, applies its
//! rules in order (each moves the scanner on from where the last one
//! stopped, or fails), and places the selection where it ended. If a
//! rule fails, the selection stays as it was: all or nothing, and free,
//! because only the scanner moved.

use super::sealed::Sealed;
use super::{run_each, Command, Run, SelectionOp};
use crate::selection::Selection;
use crate::text::{PieceTree, Scanner};

/// Where [`go`] can head: char by char ([`Left`], [`Right`], a
/// [`Direction`]) or line by line ([`Up`], [`Down`]). Types, not values,
/// so each motion is compiled for one heading, without a branch on it.
pub trait Heading: Sealed + Copy {}

/// A heading that reads chars: [`Right`] (toward the end of the text) or
/// [`Left`]. Its rules are char rules: `by`, `over`, `until`, `through`.
pub trait Direction: Heading {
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
impl Heading for Right {}
impl Heading for Left {}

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
    type Output;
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

/// How a heading travels with rules `R`: from `from`, with the goal
/// column if the motion starts at the head, to where it ends and the
/// goal to keep; `None` if a rule failed.
pub trait Travel<R>: Heading {
    #[doc(hidden)]
    fn travel(text: &PieceTree, rules: &R, from: usize, goal: Option<usize>) -> Option<(usize, Option<usize>)>;
}

/// A heading whose rules read chars: the directions [`Left`] and
/// [`Right`], which step from where they are, and the targets
/// ([`LineStart`], [`LineEnd`], [`TextStart`], [`TextEnd`]), which jump
/// first and then scan into the text, away from the edge they jumped to.
pub trait ScanHeading: Heading {
    /// The direction the rules scan in.
    #[doc(hidden)]
    type Scan: Direction;
    /// Does it jump? A jump without rules is only the jump; a direction
    /// without rules steps one char.
    #[doc(hidden)]
    const JUMPS: bool;
    /// Where the rules start: `from` for a direction, the target for a
    /// jump. A jump never fails: landing where it is changes nothing,
    /// which is what `fallback` looks for (smart Home).
    #[doc(hidden)]
    fn jump(text: &PieceTree, from: usize) -> usize;
}

impl ScanHeading for Right {
    type Scan = Right;
    const JUMPS: bool = false;
    #[inline]
    fn jump(_text: &PieceTree, from: usize) -> usize {
        from
    }
}

impl ScanHeading for Left {
    type Scan = Left;
    const JUMPS: bool = false;
    #[inline]
    fn jump(_text: &PieceTree, from: usize) -> usize {
        from
    }
}

/// The start of the line the motion starts on; rules scan right
/// (`go(LineStart).over(blank)`: past the indentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineStart;

/// The end of the line the motion starts on, before its `\n` (only `\n`
/// breaks lines, so in CRLF text it lands after the `\r`); rules scan
/// left (`go(LineEnd).over(blank)`: back over trailing spaces).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEnd;

/// The start of the text; rules scan right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStart;

/// The end of the text; rules scan left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextEnd;

impl Sealed for LineStart {}
impl Sealed for LineEnd {}
impl Sealed for TextStart {}
impl Sealed for TextEnd {}
impl Heading for LineStart {}
impl Heading for LineEnd {}
impl Heading for TextStart {}
impl Heading for TextEnd {}

impl ScanHeading for LineStart {
    type Scan = Right;
    const JUMPS: bool = true;
    #[inline]
    fn jump(text: &PieceTree, from: usize) -> usize {
        let line = text.line_of(from).expect("selections fit the text");
        text.line_start(line).expect("the line of an offset exists")
    }
}

impl ScanHeading for LineEnd {
    type Scan = Left;
    const JUMPS: bool = true;
    #[inline]
    fn jump(text: &PieceTree, from: usize) -> usize {
        let line = text.line_of(from).expect("selections fit the text");
        // Just before the next line's start, its `\n`; the last line ends
        // with the text.
        text.line_start(line + 1).map_or(text.len(), |next| next - 1)
    }
}

impl ScanHeading for TextStart {
    type Scan = Right;
    const JUMPS: bool = true;
    #[inline]
    fn jump(_text: &PieceTree, _from: usize) -> usize {
        0
    }
}

impl ScanHeading for TextEnd {
    type Scan = Left;
    const JUMPS: bool = true;
    #[inline]
    fn jump(text: &PieceTree, _from: usize) -> usize {
        text.len()
    }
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

/// A line up, toward the start of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Up;

/// A line down, toward the end of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Down;

impl Sealed for Up {}
impl Sealed for Down {}
impl Heading for Up {}
impl Heading for Down {}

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

impl<R: LineRule> LineRule for Repeat<R> {
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        for round in 0..self.1 {
            let before = *line;
            if !self.0.lines(line, last, up) {
                *line = before;
                return round > 0;
            }
        }
        true
    }
}

/// A heading that steps, char by char or line by line: [`Left`],
/// [`Right`], [`Up`], [`Down`]. Only these can [`repeat`](Go::repeat):
/// repeating a jump would land where the first one did.
pub trait Steps: Heading {}

impl Steps for Left {}
impl Steps for Right {}
impl Steps for Up {}
impl Steps for Down {}

/// A rule for [`Up`] and [`Down`]: how many lines. Only `by(n)` (and the
/// implicit one line) for now; line patterns (vim's `}`, skipping blank
/// lines) would come here.
pub trait LineRule: Sealed {
    /// Move `line` (of `0..=last`) up or down; `false` if it failed.
    #[doc(hidden)]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool;
}

impl LineRule for Implicit {
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        By(1).lines(line, last, up)
    }
}

/// `n` lines, or as many as there are; fails only on the first line
/// going up or the last going down (`go(Up).fallback(go(TextStart))`
/// makes that jump, as CUA editors do).
impl LineRule for By {
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        let moved = if up { self.0.min(*line) } else { self.0.min(last - *line) };
        if up {
            *line -= moved;
        } else {
            *line += moved;
        }
        moved > 0 || self.0 == 0
    }
}

impl<A: LineRule, B: LineRule> LineRule for Chain<A, B> {
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        self.0.lines(line, last, up) && self.1.lines(line, last, up)
    }
}

impl<R: LineRule> Travel<R> for Up {
    #[inline(always)]
    fn travel(text: &PieceTree, rules: &R, from: usize, goal: Option<usize>) -> Option<(usize, Option<usize>)> {
        vertical(text, rules, from, goal, true)
    }
}

impl<R: LineRule> Travel<R> for Down {
    #[inline(always)]
    fn travel(text: &PieceTree, rules: &R, from: usize, goal: Option<usize>) -> Option<(usize, Option<usize>)> {
        vertical(text, rules, from, goal, false)
    }
}

/// Up or down by lines, into the goal column (the column of `from` if
/// there is no goal yet), or the line's end if it is shorter. Lines come
/// from the line index, so a long line costs nothing to cross; only the
/// columns are walked char by char.
///
/// Columns count chars for now: right for plain text, not for tabs or
/// wide chars (that needs the view).
#[inline]
fn vertical(text: &PieceTree, rules: &impl LineRule, from: usize, goal: Option<usize>, up: bool) -> Option<(usize, Option<usize>)> {
    let line = text.line_of(from).expect("selections fit the text");
    let goal = goal.unwrap_or_else(|| column(text, line, from));
    let mut target = line;
    if !rules.lines(&mut target, text.line_count() - 1, up) {
        return None;
    }
    Some((at_column(text, target, goal), Some(goal)))
}

/// The column of `offset` on `line`, its line: chars from the line start.
fn column(text: &PieceTree, line: usize, offset: usize) -> usize {
    let start = text.line_start(line).expect("the line of an offset exists");
    let mut scanner = text.scanner(start).expect("a line start is a char boundary");
    let mut column = 0;
    while scanner.offset() < offset {
        scanner.next();
        column += 1;
    }
    column
}

/// The offset of char `column` on `line`, or the line's end if it is
/// shorter: walks from the line start and stops at the column or `\n`.
#[inline]
fn at_column(text: &PieceTree, line: usize, column: usize) -> usize {
    let start = text.line_start(line).expect("the line exists");
    let mut scanner = text.scanner(start).expect("a line start is a char boundary");
    for _ in 0..column {
        match scanner.peek() {
            None | Some('\n') => break,
            Some(_) => {
                scanner.next();
            }
        }
    }
    scanner.offset()
}

/// What a motion does with the selection once it knows where it ended:
/// [`Move`] (the default), [`Extend`], [`Select`], [`On`]. Set with
/// [`Go::extend`], [`Go::select`], [`Go::on`]; a motion has one.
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
    /// Where the motion starts in `selection`.
    #[doc(hidden)]
    fn start(&self, selection: Selection) -> usize;
    /// The new selection, from the old one, where the motion started
    /// (`from`) and where it ended (`to`). Every action forgets the goal
    /// column: moving sideways ends vertical movement.
    #[doc(hidden)]
    fn place(&self, old: Selection, from: usize, to: usize) -> Selection;
}

/// The default action: from the head, the selection becomes a cursor
/// where the motion ended. A selection doesn't collapse to one of its
/// ends first: that is an editor's policy, a composition for later.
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

/// `.on(side)`: move one end of the selection, the other stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct On(pub Side);

/// The end of a selection that [`On`] moves.
///
/// `Start` and `End` are the left and right ends, whichever of anchor
/// and head they are, and keep that role: in a backward selection
/// `Start` moves the head. They never cross: an end pushed past the
/// other collapses the selection there. `Head` moves the head, the same
/// as [`Extend`] (which is the name to use); `Anchor` may pass the head,
/// which turns the selection around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Start,
    End,
    Head,
    Anchor,
}

impl Sealed for Move {}
impl Sealed for Extend {}
impl Sealed for Select {}
impl Sealed for On {}

impl Action for Move {
    #[inline]
    fn start(&self, selection: Selection) -> usize {
        selection.head
    }
    #[inline]
    fn place(&self, _old: Selection, _from: usize, to: usize) -> Selection {
        Selection::cursor(to)
    }
}

impl Action for Extend {
    #[inline]
    fn start(&self, selection: Selection) -> usize {
        selection.head
    }
    #[inline]
    fn place(&self, old: Selection, _from: usize, to: usize) -> Selection {
        Selection::new(old.anchor, to)
    }
}

impl Action for Select {
    #[inline]
    fn start(&self, selection: Selection) -> usize {
        selection.head
    }
    #[inline]
    fn place(&self, _old: Selection, from: usize, to: usize) -> Selection {
        Selection::new(from, to)
    }
}

impl Action for On {
    #[inline]
    fn start(&self, selection: Selection) -> usize {
        match self.0 {
            Side::Start => selection.start(),
            Side::End => selection.end(),
            Side::Head => selection.head,
            Side::Anchor => selection.anchor,
        }
    }
    #[inline]
    fn place(&self, old: Selection, _from: usize, to: usize) -> Selection {
        // In a cursor both ends are the same: the anchor counts as the
        // start, the head as the end.
        let forward = old.anchor <= old.head;
        match self.0 {
            Side::Head => Selection::new(old.anchor, to),
            Side::Anchor => Selection::new(to, old.head),
            Side::Start if to >= old.end() => Selection::cursor(old.end()),
            Side::End if to <= old.start() => Selection::cursor(old.start()),
            Side::Start if forward => Selection::new(to, old.head),
            Side::Start => Selection::new(old.anchor, to),
            Side::End if forward => Selection::new(old.anchor, to),
            Side::End => Selection::new(to, old.head),
        }
    }
}

/// A motion: a direction, rules and an action. Made by [`go`], then
/// added to with [`by`](Self::by), [`over`](Self::over),
/// [`until`](Self::until), [`through`](Self::through), and given an
/// action with [`extend`](Self::extend), [`select`](Self::select) or
/// [`on`](Self::on), anywhere among the rules. Its type spells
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
    /// Where this motion takes one selection in `text`.
    ///
    /// The goal column belongs to the head: a motion starting there
    /// reads it, and the new selection keeps the one the motion returns
    /// if the head is where the motion ended (vertical motions return
    /// one, the others `None`, so they forget it).
    ///
    /// `#[inline]` with `run` and `SelectionSet::transform`: compiled in
    /// the caller's crate, these must land in one codegen unit, or each
    /// cursor pays calls between them (1.56× the arrow keys without).
    #[inline(always)]
    fn apply(&self, text: &PieceTree, selection: Selection) -> Selection {
        let from = self.action.start(selection);
        let goal = selection.goal.filter(|_| from == selection.head);
        let Some((to, goal)) = D::travel(text, &self.rules, from, goal) else {
            return selection;
        };
        let mut new = self.action.place(selection, from, to);
        if new.head == to {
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

    /// Move one end of the selection: [`Start`](Side::Start),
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
    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        run_each(self, cx);
    }
}
