//! Position types shared by all text structures.

use std::fmt;

/// Which way `clip` snaps a position that falls inside a char.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bias {
    /// Snap to the start of the char.
    Left,
    /// Snap to the end of the char.
    Right,
}

/// What a column counts: how [`Position`]s are converted to and from
/// offsets. A language server negotiates it (`positionEncoding`), so it
/// is chosen at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Unit {
    /// Bytes of UTF-8: tree-sitter's columns, and LSP's `"utf-8"`.
    Bytes,
    /// UTF-16 code units: LSP's default, `"utf-16"`. A char past
    /// U+FFFF (`🦀`) is two.
    Utf16,
    /// Chars (Unicode scalar values): LSP's `"utf-32"`.
    Chars,
}

impl Unit {
    /// How many of this unit `s` holds.
    pub(crate) fn measure(self, s: &str) -> usize {
        match self {
            Self::Bytes => s.len(),
            Self::Chars => s.chars().count(),
            // One per char, and one more for each char past U+FFFF: the
            // chars whose UTF-8 is 4 bytes, which start with 0xF0..=0xF4.
            Self::Utf16 => s.chars().count() + s.bytes().filter(|&b| b >= 0xF0).count(),
        }
    }

    /// How many of this unit `c` is.
    pub(crate) fn width(self, c: char) -> usize {
        match self {
            Self::Bytes => c.len_utf8(),
            Self::Utf16 => c.len_utf16(),
            Self::Chars => 1,
        }
    }
}

/// A line and a column, both from 0, the column in some [`Unit`]: what
/// a language server sends and takes (LSP's `Position`). Ordering
/// compares the line first, then the column.
///
/// Every byte before a line's `\n` is in its columns, the `\r` of a
/// `\r\n` included (ADR 2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    /// The line, from 0.
    pub line: usize,
    /// The column, from 0, in the unit it is converted with.
    pub column: usize,
}

impl Position {
    /// The position at `line`, `column`.
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// A position as line and column, both 0-based.
///
/// The column is in **bytes** from the line start. Ordering compares
/// the line first, then the column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    /// The line, from 0.
    pub line: usize,
    /// Bytes from the start of the line.
    pub byte_col: usize,
}

impl Point {
    /// The point at `line`, `byte_col`.
    pub fn new(line: usize, byte_col: usize) -> Self {
        Self { line, byte_col }
    }
}

/// An invalid byte offset, range or point in a text structure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PositionError {
    /// The offset is past the end of the document.
    OutOfBounds {
        /// The offset given.
        offset: usize,
        /// The document's length in bytes.
        len: usize,
    },
    /// The offset falls inside a UTF-8 character.
    NotCharBoundary(usize),
    /// The range ends before it starts, e.g. `5..3`.
    ReversedRange {
        /// Where the range starts.
        start: usize,
        /// Where it ends, before `start`.
        end: usize,
    },
    /// The document has no such line.
    LineOutOfBounds {
        /// The line given.
        line: usize,
        /// How many lines the document has.
        line_count: usize,
    },
    /// The column is past the end of its line.
    ColumnOutOfBounds {
        /// The line.
        line: usize,
        /// The column given, in bytes.
        byte_col: usize,
    },
    /// A [`Position`]'s column is past the end of its line.
    ColumnPastLineEnd {
        /// The line.
        line: usize,
        /// The column given, in the unit asked for.
        column: usize,
    },
    /// A [`Position`]'s column falls inside a char: inside its UTF-8
    /// bytes, or between the halves of a UTF-16 surrogate pair.
    ColumnInsideChar {
        /// The line.
        line: usize,
        /// The column given, in the unit asked for.
        column: usize,
    },
}

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { offset, len } => {
                write!(f, "offset {offset} is past the document end ({len})")
            }
            Self::NotCharBoundary(offset) => {
                write!(f, "byte offset {offset} is not a char boundary")
            }
            Self::ReversedRange { start, end } => {
                write!(f, "range {start}..{end} ends before it starts")
            }
            Self::LineOutOfBounds { line, line_count } => {
                write!(f, "line {line} doesn't exist (document has {line_count})")
            }
            Self::ColumnOutOfBounds { line, byte_col } => {
                write!(f, "byte column {byte_col} is past the end of line {line}")
            }
            Self::ColumnPastLineEnd { line, column } => {
                write!(f, "column {column} is past the end of line {line}")
            }
            Self::ColumnInsideChar { line, column } => {
                write!(f, "column {column} of line {line} falls inside a char")
            }
        }
    }
}

impl std::error::Error for PositionError {}
