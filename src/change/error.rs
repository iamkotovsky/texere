//! Why a patch can't be built or applied.

use std::fmt;

/// A change doesn't fit what it is used with: the document it is applied
/// to or inverted against, or the change it is composed with. Returned
/// by `Patch::apply`, `invert`, `compose`, and `PieceTree::apply`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApplyError {
    /// The document length differs from `Patch::len_before`.
    LengthMismatch {
        /// The length the change was made for.
        expected: usize,
        /// The length of the document it met.
        actual: usize,
    },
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
#[non_exhaustive]
pub enum EditError {
    /// The range ends before it starts, e.g. `5..3`.
    ReversedRange {
        /// Where the range starts.
        start: usize,
        /// Where it ends, before `start`.
        end: usize,
    },
    /// The range ends past the end of the document.
    OutOfBounds {
        /// Where the range ends.
        end: usize,
        /// The document's length in bytes.
        len: usize,
    },
    /// The edit starts before the previous one ended: the edits overlap
    /// or are not sorted.
    Overlap {
        /// Where this edit starts.
        start: usize,
        /// Where the previous one ended, after `start`.
        previous_end: usize,
    },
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
