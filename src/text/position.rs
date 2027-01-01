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

/// A position as line and column, both 0-based.
///
/// The column is in **bytes** from the line start. Ordering compares
/// the line first, then the column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: usize,
    pub byte_col: usize,
}

impl Point {
    pub fn new(line: usize, byte_col: usize) -> Self {
        Self { line, byte_col }
    }
}

/// An invalid byte offset, range or point in a text structure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PositionError {
    /// The offset is past the end of the document.
    OutOfBounds { offset: usize, len: usize },
    /// The offset falls inside a UTF-8 character.
    NotCharBoundary(usize),
    /// The range ends before it starts, e.g. `5..3`.
    ReversedRange { start: usize, end: usize },
    /// The document has no such line.
    LineOutOfBounds { line: usize, line_count: usize },
    /// The column is past the end of its line.
    ColumnOutOfBounds { line: usize, byte_col: usize },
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
        }
    }
}

impl std::error::Error for PositionError {}
