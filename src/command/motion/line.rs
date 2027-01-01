//! Line rules and vertical motion: `Up` and `Down` by lines, into the
//! goal column.

use super::heading::{Down, Up};
use super::rule::{By, Chain, Implicit, Repeat};
use super::{Action, Go, Travel};
use crate::command::sealed::Sealed;
use crate::text::PieceTree;

/// A rule for [`Up`] and [`Down`]: how many lines. Only `by(n)` (and the
/// implicit one line) for now; line patterns (vim's `}`, skipping blank
/// lines) would come here.
pub trait LineRule: Sealed {
    /// Set by [`OrEnd`]: where the rules fail, go to the edge of the
    /// text instead. Known per type, so the check compiles away; every
    /// rule that wraps others passes it on, or a rule chained after
    /// `or_end()` would drop it.
    #[doc(hidden)]
    const OR_END: bool = false;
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
    const OR_END: bool = A::OR_END || B::OR_END;
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        self.0.lines(line, last, up) && self.1.lines(line, last, up)
    }
}

impl<R: LineRule> LineRule for Repeat<R> {
    const OR_END: bool = R::OR_END;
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

/// `or_end()`: the line rules, or the edge of the text where they fail.
///
/// No line above or below to go to: its start going up, its end going
/// down. A vertical move all the same, so it keeps the goal column, and
/// the way back finds it: the CUA ↑ and ↓ keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrEnd<R>(pub R);

impl<R> Sealed for OrEnd<R> {}

impl<R: LineRule> LineRule for OrEnd<R> {
    const OR_END: bool = true;
    #[inline]
    fn lines(&self, line: &mut usize, last: usize, up: bool) -> bool {
        self.0.lines(line, last, up)
    }
}

impl<D: Travel<OrEnd<R>>, R, A: Action> Go<D, R, A> {
    /// Where the motion fails, go to the edge of the text instead: the
    /// start going up, the end going down, keeping the goal column (CUA
    /// ↑ on the first line). Only for [`Up`] and [`Down`], and last: no
    /// rule follows it.
    ///
    /// ```
    /// use texere::command::{go, Down, Up};
    /// use texere::document::Document;
    ///
    /// let mut doc = Document::from_str("hello\nworld");
    /// let mut caret = doc.cursor(0).unwrap();
    /// doc.run(&mut caret, go(Down)).unwrap();          // column 0 of "world"
    /// doc.run(&mut caret, go(Down).or_end()).unwrap(); // no line below: the end
    /// assert_eq!(doc.current(&mut caret).unwrap().primary().head, 11);
    /// ```
    ///
    /// ```compile_fail
    /// use texere::command::{go, Right};
    /// let _ = go(Right).or_end(); // only for Up and Down, for now
    /// ```
    pub fn or_end(self) -> Go<D, OrEnd<R>, A> {
        Go { direction: self.direction, rules: OrEnd(self.rules), action: self.action }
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
fn vertical<R: LineRule>(text: &PieceTree, rules: &R, from: usize, goal: Option<usize>, up: bool) -> Option<(usize, Option<usize>)> {
    let line = text.line_of(from).expect("selections fit the text");
    let goal = goal.unwrap_or_else(|| column(text, line, from));
    let mut target = line;
    if !rules.lines(&mut target, text.line_count() - 1, up) {
        // `or_end`: the edge, still a vertical move, so the goal stays.
        return R::OR_END.then(|| (if up { 0 } else { text.len() }, Some(goal)));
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
