//! Where a motion heads: char by char (`Left`, `Right`), to a
//! target (`LineStart`, `TextEnd`…), or line by line (`Up`, `Down`).

use crate::command::sealed::Sealed;
use crate::text::{PieceTree, Scanner};

/// Where [`go`](super::go) can head: char by char ([`Left`], [`Right`], a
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

/// A heading whose rules read chars.
///
/// The directions [`Left`] and [`Right`], which step from where they
/// are, and the targets ([`LineStart`], [`LineEnd`], [`TextStart`],
/// [`TextEnd`]), which jump first and then scan into the text, away
/// from the edge they jumped to.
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

/// A heading that steps, char by char or line by line: [`Left`],
/// [`Right`], [`Up`], [`Down`]. Only these can [`repeat`](super::Go::repeat):
/// repeating a jump would land where the first one did.
pub trait Steps: Heading {}

impl Steps for Left {}
impl Steps for Right {}
impl Steps for Up {}
impl Steps for Down {}
