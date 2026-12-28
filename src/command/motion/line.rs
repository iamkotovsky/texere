//! Line rules and vertical motion: `Up` and `Down` by lines, into the
//! goal column.

use super::heading::{Down, Up};
use super::rule::{By, Chain, Implicit, Repeat};
use super::Travel;
use crate::command::sealed::Sealed;
use crate::text::PieceTree;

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
