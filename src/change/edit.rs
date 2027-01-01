//! Edits: a range and its replacement, and the patch made of them.

use std::borrow::Cow;
use std::ops::Range;

use super::{EditError, Patch, TextSource};

/// One edit: replace `range` of the old document with `text`.
///
/// - insert: empty range, e.g. `5..5` → `"x"`
/// - delete: empty text, e.g. `3..7` → `""`
/// - replace: both non-empty
///
/// The text is a `Cow`: borrowed when the caller has it anyway (every
/// cursor typing the same `"a"` shares one `&str`, nothing is
/// allocated), owned when the edit has to outlive its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit<'a> {
    /// The bytes replaced, in the text before the edit; empty for an
    /// insert.
    pub range: Range<usize>,
    /// What replaces them; empty for a delete.
    pub text: Cow<'a, str>,
}

impl<'a> Edit<'a> {
    /// `text` is a `&str` (borrowed) or a `String` (owned).
    pub fn new(range: Range<usize>, text: impl Into<Cow<'a, str>>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

impl Patch {
    /// Build a change for `doc` from an edit list.
    ///
    /// Edits use offsets in `doc` (the old document) and must be sorted
    /// and non-overlapping. Touching is fine: `3..5` followed by `5..5`.
    /// Several inserts at the same offset are applied in the given order.
    ///
    /// `doc` is any [`TextSource`]: a `&str`, or a `PieceTree`, which saves
    /// rendering it. Only its length and char boundaries are read.
    ///
    /// ```text
    /// doc:    "hello world"
    /// edits:  [5..5 → "!", 11..11 → "!"]
    /// ops:    Retain(5), Insert("!"), Retain(6), Insert("!")
    /// ```
    ///
    /// # Errors
    ///
    /// See [`EditError`]. Validation stops at the first bad edit.
    pub fn from_edits<'a, D: TextSource + ?Sized>(
        doc: &D,
        edits: impl IntoIterator<Item = Edit<'a>>,
    ) -> Result<Self, EditError> {
        let mut patch = Self::new();
        let mut pos = 0; // end of the previous edit in `doc`

        for Edit { range, text } in edits {
            let Range { start, end } = range;
            if start > end {
                return Err(EditError::ReversedRange { start, end });
            }
            if end > doc.len() {
                return Err(EditError::OutOfBounds {
                    end,
                    len: doc.len(),
                });
            }
            if start < pos {
                return Err(EditError::Overlap {
                    start,
                    previous_end: pos,
                });
            }
            for offset in [start, end] {
                if !doc.is_char_boundary(offset) {
                    return Err(EditError::NotCharBoundary(offset));
                }
            }

            patch.retain(start - pos); // unchanged text before the edit
            patch.delete(end - start);
            patch.insert(&text);
            pos = end;
        }

        patch.retain(doc.len() - pos); // unchanged tail
        Ok(patch)
    }
}
