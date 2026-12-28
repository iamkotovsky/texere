//! `TextSource`: what `Patch` needs to read from a document.

use std::ops::Range;

/// Read access to a document, for building and inverting a `Patch`
/// without rendering the whole document into a `String` first.
///
/// `Patch::from_edits` only needs `len` and `is_char_boundary`;
/// `Patch::invert` also needs the text it deletes (`slice_into`). The
/// text types implement it with O(log n) lookups, so building a change
/// costs O(edits · log n) instead of O(document).
///
/// Defined here, not in `text`, so that `change` does not depend on
/// `text`: `text` depends on `change` (for `apply`), and implements this
/// trait for its types.
pub trait TextSource {
    /// Length in bytes.
    fn len(&self) -> usize;

    /// Is the document empty?
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Is `offset` inside the document and not inside a char? Like
    /// `str::is_char_boundary`.
    fn is_char_boundary(&self, offset: usize) -> bool;

    /// Append the text in `range` to `out`.
    ///
    /// Callers only pass ranges they have checked: ordered, in bounds and
    /// on char boundaries. Implementations may panic on others.
    fn slice_into(&self, range: Range<usize>, out: &mut String);
}

impl TextSource for str {
    fn len(&self) -> usize {
        str::len(self)
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        str::is_char_boundary(self, offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        out.push_str(&self[range]);
    }
}

/// So that `&my_string` works without `.as_str()`.
impl TextSource for String {
    fn len(&self) -> usize {
        self.as_str().len()
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.as_str().is_char_boundary(offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        TextSource::slice_into(self.as_str(), range, out);
    }
}

/// So that a reference works where the referenced type does (`&&str`,
/// `&&PieceTree`).
impl<T: TextSource + ?Sized> TextSource for &T {
    fn len(&self) -> usize {
        T::len(self)
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        T::is_char_boundary(self, offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        T::slice_into(self, range, out);
    }
}
