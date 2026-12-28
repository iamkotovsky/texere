//! Why a patch can't be built or applied.

use std::fmt;


/// A change doesn't fit what it is used with: the document it is applied
/// to or inverted against, or the change it is composed with. Returned
/// by `Patch::apply`, `invert`, `compose`, and the text structures'
/// `apply` (`PieceTree::apply`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The document length differs from `Patch::len_before`.
    LengthMismatch { expected: usize, actual: usize },
    /// An operation ends at this byte offset, inside a UTF-8 character.
    NotCharBoundary(usize),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch { expected, actual } => write!(
                f,
                "change expects a document of {expected} bytes, got {actual}"
            ),
            Self::NotCharBoundary(pos) => {
                write!(f, "byte offset {pos} is not a char boundary")
            }
        }
    }
}

impl std::error::Error for ApplyError {}

/// Why `Patch::from_edits` rejected an edit list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The range ends before it starts, e.g. `5..3`.
    ReversedRange { start: usize, end: usize },
    /// The range ends past the end of the document.
    OutOfBounds { end: usize, len: usize },
    /// The edit starts before the previous one ended: the edits overlap
    /// or are not sorted.
    Overlap { start: usize, previous_end: usize },
    /// A range boundary falls inside a UTF-8 character.
    NotCharBoundary(usize),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReversedRange { start, end } => {
                write!(f, "edit range {start}..{end} ends before it starts")
            }
            Self::OutOfBounds { end, len } => {
                write!(f, "edit ends at {end}, past the document end ({len})")
            }
            Self::Overlap {
                start,
                previous_end,
            } => write!(
                f,
                "edit starts at {start}, before the previous edit ends \
                 ({previous_end}): edits overlap or are not sorted"
            ),
            Self::NotCharBoundary(pos) => {
                write!(f, "byte offset {pos} is not a char boundary")
            }
        }
    }
}

impl std::error::Error for EditError {}
