//! Applying a patch to a document, and inverting it against one.


use super::{ApplyError, Operation, Patch, TextSource};

impl Patch {
    /// Apply this change to `doc` and return the new document.
    ///
    /// # Errors
    ///
    /// - [`ApplyError::LengthMismatch`] if `doc.len() != self.len_before()`:
    ///   the change was made for a different document version.
    /// - [`ApplyError::NotCharBoundary`] if a `Retain` or `Delete` ends
    ///   inside a UTF-8 character of `doc`.
    pub fn apply(&self, doc: &str) -> Result<String, ApplyError> {
        self.check_len(doc)?;
        let mut out = String::with_capacity(self.len_after);
        let mut pos = 0; // position in the old document
        for op in self.ops() {
            match op {
                Operation::Retain(n) => {
                    let end = char_boundary(doc, pos + n)?;
                    out.push_str(&doc[pos..end]);
                    pos = end;
                }
                Operation::Delete(n) => pos = char_boundary(doc, pos + n)?,
                Operation::Insert(text) => out.push_str(text),
            }
        }
        Ok(out)
    }

    /// The change that undoes this one: it turns the new document back
    /// into `doc`. `doc` is the *old* document (the one this change
    /// applies to), needed because the inverse must re-insert the text
    /// this change deletes.
    ///
    /// `doc` is any [`TextSource`]; of its text, only what this change
    /// deletes is read.
    ///
    /// ```text
    /// doc:      "foo bar baz"
    /// self:     Retain(4), Insert("qux"), Delete(3), Retain(4)
    /// inverse:  Retain(4), Insert("bar"), Delete(3), Retain(4)
    /// ```
    ///
    /// # Errors
    ///
    /// The same as [`Patch::apply`]: `doc` must be the document this
    /// change was made for.
    pub fn invert<D: TextSource + ?Sized>(&self, doc: &D) -> Result<Self, ApplyError> {
        self.check_len(doc)?;
        let mut inverse = Self::new();
        let mut pos = 0; // position in the old document
        let mut deleted = String::new(); // reused for every Delete
        for op in self.ops() {
            match op {
                Operation::Retain(n) => {
                    pos = char_boundary(doc, pos + n)?;
                    inverse.retain(n);
                }
                Operation::Delete(n) => {
                    let end = char_boundary(doc, pos + n)?;
                    // Put the deleted text back.
                    deleted.clear();
                    doc.slice_into(pos..end, &mut deleted);
                    inverse.insert(&deleted);
                    pos = end;
                }
                Operation::Insert(text) => inverse.delete(text.len()), // remove what was added
            }
        }
        Ok(inverse)
    }

    fn check_len<D: TextSource + ?Sized>(&self, doc: &D) -> Result<(), ApplyError> {
        if doc.len() == self.len_before {
            Ok(())
        } else {
            Err(ApplyError::LengthMismatch {
                expected: self.len_before,
                actual: doc.len(),
            })
        }
    }
}

/// Returns `pos` if it is a char boundary in `doc`, an error otherwise.
/// `pos` never exceeds `doc.len()` here: callers check the length first
/// (`check_len`), so the operations cover exactly the document.
fn char_boundary<D: TextSource + ?Sized>(doc: &D, pos: usize) -> Result<usize, ApplyError> {
    if doc.is_char_boundary(pos) {
        Ok(pos)
    } else {
        Err(ApplyError::NotCharBoundary(pos))
    }
}
