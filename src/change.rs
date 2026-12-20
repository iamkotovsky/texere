//! Changes to a document.
//!
//! `Changes` turns one document version into the next. It is stored
//! as a sequence of operations that walks the *whole* old document from
//! start to end:
//!
//! - `Retain(n)`: copy the next `n` bytes of the old document.
//! - `Delete(n)`: skip the next `n` bytes of the old document.
//! - `Insert(text)`: write `text` into the new document.
//!
//! ```text
//! old:  "hello world"
//! ops:  Retain(5), Insert("!"), Retain(6), Insert("!")
//! new:  "hello! world!"
//! ```

use std::fmt;
use std::ops::Range;

/// Text carried by an `Insert`. An alias so it can later become a
/// small-string type without touching the rest of the code.
pub type Text = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Retain(usize),
    Delete(usize),
    Insert(Text),
}

/// One edit: replace `range` of the old document with `text`.
///
/// - insert: empty range, e.g. `5..5` → `"x"`
/// - delete: empty text, e.g. `3..7` → `""`
/// - replace: both non-empty
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: Text,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<Text>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

/// Which side of inserted text a position sticks to, for a position
/// exactly where text is inserted.
///
/// ```text
/// "ab", insert "X" at 1, position 1:
///   Before → "a|Xb"   (e.g. a bookmark or selection anchor)
///   After  → "aX|b"   (e.g. the cursor that is typing)
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assoc {
    Before,
    After,
}

/// A change from one document version to the next.
///
/// Invariants, kept by the builder methods:
/// - `len_before` = sum of `Retain` + `Delete` lengths,
/// - `len_after`  = sum of `Retain` + `Insert` lengths,
/// - canonical form: no empty operations, no two neighbours of the same
///   kind, and an `Insert` always comes before an adjacent `Delete`.
///   So one change has exactly one representation and `==` works.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    ops: Vec<Operation>,
    len_before: usize,
    len_after: usize,
}

impl Changes {
    /// An empty `Changes`. Grow it with `retain`, `delete` and `insert`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a change for `doc` from an edit list.
    ///
    /// Edits use offsets in `doc` (the old document) and must be sorted
    /// and non-overlapping. Touching is fine: `3..5` followed by `5..5`.
    /// Several inserts at the same offset are applied in the given order.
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
    pub fn from_edits(
        doc: &str,
        edits: impl IntoIterator<Item = Edit>,
    ) -> Result<Self, EditError> {
        let mut changes = Self::new();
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

            changes.retain(start - pos); // unchanged text before the edit
            changes.delete(end - start);
            changes.insert(&text);
            pos = end;
        }

        changes.retain(doc.len() - pos); // unchanged tail
        Ok(changes)
    }

    /// Length in bytes of the document this change applies to.
    pub fn len_before(&self) -> usize {
        self.len_before
    }

    /// Length in bytes of the document this change produces.
    pub fn len_after(&self) -> usize {
        self.len_after
    }

    pub fn ops(&self) -> &[Operation] {
        &self.ops
    }

    /// Keep the next `n` bytes unchanged.
    pub fn retain(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        self.len_after += n;
        match self.ops.last_mut() {
            Some(Operation::Retain(last)) => *last += n,
            _ => self.ops.push(Operation::Retain(n)),
        }
    }

    /// Remove the next `n` bytes.
    pub fn delete(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        match self.ops.last_mut() {
            Some(Operation::Delete(last)) => *last += n,
            _ => self.ops.push(Operation::Delete(n)),
        }
    }

    /// Insert `text` at the current position.
    pub fn insert(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.len_after += text.len();

        // "Delete 3 then insert x" and "insert x then delete 3" mean the
        // same thing. Canonical order: Insert first. So if the last op is
        // a Delete, the insert goes in front of it.
        let at = match self.ops.last() {
            Some(Operation::Delete(_)) => self.ops.len() - 1,
            _ => self.ops.len(),
        };

        // Merge with an Insert right before that position.
        if at > 0
            && let Operation::Insert(prev) = &mut self.ops[at - 1]
        {
            prev.push_str(text);
            return;
        }
        self.ops.insert(at, Operation::Insert(text.into()));
    }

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
        for op in &self.ops {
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
    /// ```text
    /// doc:      "foo bar baz"
    /// self:     Retain(4), Insert("qux"), Delete(3), Retain(4)
    /// inverse:  Retain(4), Insert("bar"), Delete(3), Retain(4)
    /// ```
    ///
    /// # Errors
    ///
    /// The same as [`Changes::apply`]: `doc` must be the document this
    /// change was made for.
    pub fn invert(&self, doc: &str) -> Result<Self, ApplyError> {
        self.check_len(doc)?;
        let mut inverse = Self::new();
        let mut pos = 0; // position in the old document
        for op in &self.ops {
            match op {
                Operation::Retain(n) => {
                    pos = char_boundary(doc, pos + n)?;
                    inverse.retain(*n);
                }
                Operation::Delete(n) => {
                    let end = char_boundary(doc, pos + n)?;
                    inverse.insert(&doc[pos..end]); // put the deleted text back
                    pos = end;
                }
                Operation::Insert(text) => inverse.delete(text.len()), // remove what was added
            }
        }
        Ok(inverse)
    }

    /// Map a position in the old document to the new document.
    ///
    /// - before or after all edits: shifted by what was inserted and
    ///   deleted before it,
    /// - inside deleted text: moves to the end of the replacement,
    /// - exactly at inserted text: `assoc` decides which side.
    ///
    /// Returns `None` if `pos > self.len_before()`.
    pub fn map_pos(&self, pos: usize, assoc: Assoc) -> Option<usize> {
        if pos > self.len_before {
            return None;
        }
        let mut old = 0; // start of the current op in the old document
        let mut new = 0; // start of the current op in the new document
        for op in &self.ops {
            match op {
                Operation::Retain(n) => {
                    if pos < old + n {
                        return Some(new + (pos - old)); // inside unchanged text
                    }
                    old += n;
                    new += n;
                }
                Operation::Delete(n) => {
                    if pos < old + n {
                        return Some(new); // the text under pos is gone
                    }
                    old += n;
                }
                Operation::Insert(text) => {
                    if pos == old && assoc == Assoc::Before {
                        return Some(new); // stay in front of the insert
                    }
                    new += text.len(); // insert is before pos (or pos sticks After)
                }
            }
        }
        Some(new) // pos is the end of the document
    }

    /// Combine `self` (doc0 → doc1) and `other` (doc1 → doc2) into one
    /// change doc0 → doc2.
    ///
    /// Walks both op lists at once. `other`'s ops consume what `self`
    /// produces (the middle document, doc1):
    ///
    /// ```text
    /// self:   Retain(5), Insert("!")      "hello" → "hello!"
    /// other:  Retain(6), Insert("?")      "hello!" → "hello!?"
    /// result: Retain(5), Insert("!?")     "hello" → "hello!?"
    /// ```
    ///
    /// # Errors
    ///
    /// - [`ApplyError::LengthMismatch`] if `self.len_after()` differs from
    ///   `other.len_before()`.
    /// - [`ApplyError::NotCharBoundary`] if `other` splits text inserted by
    ///   `self` inside a UTF-8 character. The offset is in doc1.
    pub fn compose(&self, other: &Changes) -> Result<Changes, ApplyError> {
        if self.len_after != other.len_before {
            return Err(ApplyError::LengthMismatch {
                expected: other.len_before,
                actual: self.len_after,
            });
        }
        let mut out = Changes::new();
        let mut a_ops = self.ops.iter().map(Part::from_op);
        let mut b_ops = other.ops.iter().map(Part::from_op);
        let mut a = a_ops.next();
        let mut b = b_ops.next();
        let mut mid = 0; // position in doc1

        loop {
            match (a, b) {
                (None, None) => break,

                // Text deleted by `self` never reaches doc1, so `other`
                // can't see it: the delete goes straight to the result.
                (Some(Part::Delete(n)), _) => {
                    out.delete(n);
                    a = a_ops.next();
                }
                // Text inserted by `other` doesn't consume doc1.
                (_, Some(Part::Insert(s))) => {
                    out.insert(s);
                    b = b_ops.next();
                }

                // Both ops cover a stretch of doc1. Handle the shorter
                // length `k`, keep the rest of the longer op for later.
                (Some(pa), Some(pb)) => {
                    let k = pa.len().min(pb.len());
                    if let Part::Insert(s) = pa
                        && !s.is_char_boundary(k)
                    {
                        return Err(ApplyError::NotCharBoundary(mid + k));
                    }
                    match (pa, pb) {
                        (Part::Retain(_), Part::Retain(_)) => out.retain(k),
                        (Part::Retain(_), Part::Delete(_)) => out.delete(k),
                        (Part::Insert(s), Part::Retain(_)) => out.insert(&s[..k]),
                        (Part::Insert(_), Part::Delete(_)) => {} // inserted, then deleted: nothing
                        _ => unreachable!("Delete in a and Insert in b are handled above"),
                    }
                    mid += k;
                    a = pa.skip(k).or_else(|| a_ops.next());
                    b = pb.skip(k).or_else(|| b_ops.next());
                }

                // One side still covers doc1 but the other has ended.
                _ => unreachable!("impossible: the lengths were checked above"),
            }
        }
        Ok(out)
    }

    fn check_len(&self, doc: &str) -> Result<(), ApplyError> {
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

/// What is left of an operation while `compose` consumes it piece by
/// piece. Borrows the insert text, so splitting it is free.
#[derive(Debug, Clone, Copy)]
enum Part<'a> {
    Retain(usize),
    Delete(usize),
    Insert(&'a str),
}

impl<'a> Part<'a> {
    fn from_op(op: &'a Operation) -> Self {
        match op {
            Operation::Retain(n) => Part::Retain(*n),
            Operation::Delete(n) => Part::Delete(*n),
            Operation::Insert(s) => Part::Insert(s),
        }
    }

    fn len(self) -> usize {
        match self {
            Part::Retain(n) | Part::Delete(n) => n,
            Part::Insert(s) => s.len(),
        }
    }

    /// The part left after consuming `k` bytes, or `None` if nothing is.
    fn skip(self, k: usize) -> Option<Self> {
        let rest = match self {
            Part::Retain(n) => Part::Retain(n - k),
            Part::Delete(n) => Part::Delete(n - k),
            Part::Insert(s) => Part::Insert(&s[k..]),
        };
        (rest.len() > 0).then_some(rest)
    }
}

/// Returns `pos` if it is a char boundary in `doc`, an error otherwise.
/// `pos` never exceeds `doc.len()` here: the length check in `apply`
/// guarantees the operations cover exactly the document.
fn char_boundary(doc: &str, pos: usize) -> Result<usize, ApplyError> {
    if doc.is_char_boundary(pos) {
        Ok(pos)
    } else {
        Err(ApplyError::NotCharBoundary(pos))
    }
}

/// Why `Changes::apply` refused to apply a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The document length differs from `Changes::len_before`.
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

/// Why `Changes::from_edits` rejected an edit list.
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

#[cfg(test)]
mod tests {
    use super::*;
    use Operation::*;

    #[test]
    fn empty_change_on_empty_doc() {
        let cs = Changes::new();
        assert_eq!(cs.apply(""), Ok("".to_string()));
    }

    #[test]
    fn two_cursors_insert() {
        let mut cs = Changes::new();
        cs.retain(5);
        cs.insert("!");
        cs.retain(6);
        cs.insert("!");
        assert_eq!(cs.len_before(), 11);
        assert_eq!(cs.len_after(), 13);
        assert_eq!(cs.apply("hello world"), Ok("hello! world!".to_string()));
    }

    #[test]
    fn replace() {
        let mut cs = Changes::new();
        cs.retain(4);
        cs.delete(3);
        cs.insert("qux");
        cs.retain(4);
        assert_eq!(cs.apply("foo bar baz"), Ok("foo qux baz".to_string()));
    }

    #[test]
    fn neighbours_of_same_kind_merge() {
        let mut cs = Changes::new();
        cs.retain(2);
        cs.retain(3);
        cs.insert("a");
        cs.insert("b");
        assert_eq!(cs.ops(), &[Retain(5), Insert("ab".into())]);
    }

    #[test]
    fn insert_goes_before_delete() {
        let mut a = Changes::new();
        a.delete(3);
        a.insert("x");

        let mut b = Changes::new();
        b.insert("x");
        b.delete(3);

        assert_eq!(a.ops(), &[Insert("x".into()), Delete(3)]);
        assert_eq!(a, b);
    }

    #[test]
    fn empty_ops_are_skipped() {
        let mut cs = Changes::new();
        cs.retain(0);
        cs.delete(0);
        cs.insert("");
        assert_eq!(cs.ops(), &[]);
    }

    #[test]
    fn wrong_document_length_is_an_error() {
        let mut cs = Changes::new();
        cs.retain(3);
        assert_eq!(
            cs.apply("hello"),
            Err(ApplyError::LengthMismatch { expected: 3, actual: 5 })
        );
    }

    #[test]
    fn retain_inside_a_char_is_an_error() {
        // "é" is 2 bytes: [0xC3, 0xA9]. Offset 1 is inside it.
        let mut cs = Changes::new();
        cs.retain(1);
        cs.delete(1);
        assert_eq!(cs.apply("é"), Err(ApplyError::NotCharBoundary(1)));
    }

    #[test]
    fn delete_inside_a_char_is_an_error() {
        let mut cs = Changes::new();
        cs.delete(1);
        cs.retain(1);
        assert_eq!(cs.apply("é"), Err(ApplyError::NotCharBoundary(1)));
    }

    // ---- from_edits ----

    #[test]
    fn no_edits_is_identity() {
        let cs = Changes::from_edits("hello", []).unwrap();
        assert_eq!(cs.ops(), &[Retain(5)]);
        assert_eq!(cs.apply("hello"), Ok("hello".to_string()));
    }

    #[test]
    fn from_edits_matches_manual_builder() {
        let doc = "hello world";
        let cs = Changes::from_edits(doc, [Edit::new(5..5, "!"), Edit::new(11..11, "!")]).unwrap();

        let mut manual = Changes::new();
        manual.retain(5);
        manual.insert("!");
        manual.retain(6);
        manual.insert("!");

        assert_eq!(cs, manual);
        assert_eq!(cs.apply(doc), Ok("hello! world!".to_string()));
    }

    #[test]
    fn from_edits_replace_and_delete() {
        let doc = "foo bar baz";
        let cs = Changes::from_edits(doc, [Edit::new(4..7, "qux"), Edit::new(7..11, "")]).unwrap();
        assert_eq!(cs.apply(doc), Ok("foo qux".to_string()));
    }

    #[test]
    fn edits_at_document_start_and_end() {
        let doc = "abc";
        let cs = Changes::from_edits(doc, [Edit::new(0..0, "<"), Edit::new(3..3, ">")]).unwrap();
        assert_eq!(cs.apply(doc), Ok("<abc>".to_string()));
    }

    #[test]
    fn inserts_at_same_offset_keep_their_order() {
        let doc = "ab";
        let cs = Changes::from_edits(doc, [Edit::new(1..1, "x"), Edit::new(1..1, "y")]).unwrap();
        assert_eq!(cs.apply(doc), Ok("axyb".to_string()));
    }

    #[test]
    fn edits_on_multibyte_chars() {
        let doc = "aéb"; // a=0, é=1..3, b=3
        let cs = Changes::from_edits(doc, [Edit::new(1..3, "🦀")]).unwrap();
        assert_eq!(cs.apply(doc), Ok("a🦀b".to_string()));
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn reversed_range_is_an_error() {
        let err = Changes::from_edits("hello", [Edit::new(3..1, "")]);
        assert_eq!(err, Err(EditError::ReversedRange { start: 3, end: 1 }));
    }

    #[test]
    fn out_of_bounds_is_an_error() {
        let err = Changes::from_edits("hello", [Edit::new(4..6, "")]);
        assert_eq!(err, Err(EditError::OutOfBounds { end: 6, len: 5 }));
    }

    #[test]
    fn overlapping_edits_are_an_error() {
        let err = Changes::from_edits("hello", [Edit::new(0..3, ""), Edit::new(2..4, "")]);
        assert_eq!(err, Err(EditError::Overlap { start: 2, previous_end: 3 }));
    }

    #[test]
    fn unsorted_edits_are_an_error() {
        let err = Changes::from_edits("hello", [Edit::new(4..4, "x"), Edit::new(1..1, "y")]);
        assert_eq!(err, Err(EditError::Overlap { start: 1, previous_end: 4 }));
    }

    #[test]
    fn edit_inside_a_char_is_an_error() {
        // "é" is bytes 0..2; offset 1 is inside it.
        let start = Changes::from_edits("é", [Edit::new(1..2, "")]);
        assert_eq!(start, Err(EditError::NotCharBoundary(1)));

        let end = Changes::from_edits("é", [Edit::new(0..1, "")]);
        assert_eq!(end, Err(EditError::NotCharBoundary(1)));
    }

    // ---- invert ----

    #[test]
    fn invert_replace() {
        let doc = "foo bar baz";
        let cs = Changes::from_edits(doc, [Edit::new(4..7, "qux")]).unwrap();
        let inv = cs.invert(doc).unwrap();

        let mut expected = Changes::new();
        expected.retain(4);
        expected.insert("bar");
        expected.delete(3);
        expected.retain(4);

        assert_eq!(inv, expected);
        assert_eq!(inv.apply("foo qux baz"), Ok(doc.to_string()));
    }

    #[test]
    fn invert_needs_the_old_document() {
        let cs = Changes::from_edits("abc", [Edit::new(0..1, "")]).unwrap();
        // "bc" is the NEW document; the inverse must be built from "abc".
        assert_eq!(
            cs.invert("bc"),
            Err(ApplyError::LengthMismatch { expected: 3, actual: 2 })
        );
    }

    // ---- map_pos ----

    use Assoc::{After, Before};

    #[test]
    fn map_pos_two_cursors_typing() {
        // "hello world" with cursors at 5 and 11, type "!" at both.
        let cs = Changes::from_edits("hello world", [Edit::new(5..5, "!"), Edit::new(11..11, "!")])
            .unwrap();
        // The typing cursors move past their "!".
        assert_eq!(cs.map_pos(5, After), Some(6));
        assert_eq!(cs.map_pos(11, After), Some(13));
        // Before: stay in front of the own "!", but still shift by the first one.
        assert_eq!(cs.map_pos(5, Before), Some(5));
        assert_eq!(cs.map_pos(11, Before), Some(12));
    }

    #[test]
    fn map_pos_around_a_replacement() {
        // "foo bar baz" → "foo qux baz"
        let cs = Changes::from_edits("foo bar baz", [Edit::new(4..7, "qux")]).unwrap();
        assert_eq!(cs.map_pos(2, After), Some(2)); // before: unchanged
        assert_eq!(cs.map_pos(4, Before), Some(4)); // at start: front of "qux"
        assert_eq!(cs.map_pos(4, After), Some(7)); // at start: end of "qux"
        assert_eq!(cs.map_pos(5, Before), Some(7)); // inside deleted: end of "qux"
        assert_eq!(cs.map_pos(7, Before), Some(7)); // right after deleted text
        assert_eq!(cs.map_pos(9, After), Some(9)); // after: shifted by 3 - 3 = 0
    }

    #[test]
    fn map_pos_around_a_delete() {
        // "abcdef" → "aef"
        let cs = Changes::from_edits("abcdef", [Edit::new(1..4, "")]).unwrap();
        assert_eq!(cs.map_pos(1, After), Some(1));
        assert_eq!(cs.map_pos(2, After), Some(1)); // inside: collapses
        assert_eq!(cs.map_pos(4, After), Some(1));
        assert_eq!(cs.map_pos(5, After), Some(2)); // after: shifted by -3
        assert_eq!(cs.map_pos(6, After), Some(3)); // end of document
    }

    #[test]
    fn map_pos_out_of_bounds() {
        let cs = Changes::from_edits("abc", []).unwrap();
        assert_eq!(cs.map_pos(3, After), Some(3));
        assert_eq!(cs.map_pos(4, After), None);
    }

    // ---- compose ----

    #[test]
    fn compose_two_inserts() {
        let a = Changes::from_edits("hello", [Edit::new(5..5, "!")]).unwrap();
        let b = Changes::from_edits("hello!", [Edit::new(6..6, "?")]).unwrap();
        let ab = a.compose(&b).unwrap();
        assert_eq!(ab.ops(), &[Retain(5), Insert("!?".into())]);
    }

    #[test]
    fn compose_delete_of_inserted_text_cancels() {
        // "xy" → "abcxy" → "acxy": b deletes the "b" that a inserted.
        let a = Changes::from_edits("xy", [Edit::new(0..0, "abc")]).unwrap();
        let b = Changes::from_edits("abcxy", [Edit::new(1..2, "")]).unwrap();
        let ab = a.compose(&b).unwrap();
        assert_eq!(ab.ops(), &[Insert("ac".into()), Retain(2)]);
    }

    #[test]
    fn compose_deletes_from_both_sides() {
        // "abcdef" → "abef" → "af"
        let a = Changes::from_edits("abcdef", [Edit::new(2..4, "")]).unwrap();
        let b = Changes::from_edits("abef", [Edit::new(1..3, "")]).unwrap();
        let ab = a.compose(&b).unwrap();
        assert_eq!(ab.ops(), &[Retain(1), Delete(4), Retain(1)]);
    }

    #[test]
    fn compose_length_mismatch() {
        let a = Changes::from_edits("abc", []).unwrap(); // produces 3 bytes
        let b = Changes::from_edits("ab", []).unwrap(); // expects 2 bytes
        assert_eq!(
            a.compose(&b),
            Err(ApplyError::LengthMismatch { expected: 2, actual: 3 })
        );
    }

    #[test]
    fn compose_split_inside_inserted_char() {
        // a inserts "é" (2 bytes); b, built by hand, cuts it in half.
        let a = Changes::from_edits("", [Edit::new(0..0, "é")]).unwrap();
        let mut b = Changes::new();
        b.retain(1);
        b.delete(1);
        assert_eq!(a.compose(&b), Err(ApplyError::NotCharBoundary(1)));
    }

    // ---- property tests ----

    mod props {
        use super::*;
        use proptest::prelude::*;
        use proptest::sample::Index;
        use proptest::test_runner::TestCaseError;

        /// Random text of up to `max` chars: any Unicode, including
        /// `\n`, `\r` and multibyte chars.
        fn text(max: usize) -> impl Strategy<Value = String> {
            prop::collection::vec(any::<char>(), 0..=max).prop_map(String::from_iter)
        }

        /// A random document and a *valid* edit list for it.
        ///
        /// Trick: pick 2 random char boundaries per edit, sort all of
        /// them, and pair them up. Sorted pairs are automatically
        /// ordered, non-overlapping ranges (possibly empty or touching).
        fn doc_and_edits() -> impl Strategy<Value = (String, Vec<Edit>)> {
            (text(40), raw_edits()).prop_map(|(doc, raw)| {
                let edits = make_edits(&doc, raw);
                (doc, edits)
            })
        }

        /// A random document and two changes in a row: `a` for the
        /// document, `b` for the document `a` produces.
        fn doc_and_two_changes() -> impl Strategy<Value = (String, Changes, Changes)> {
            (doc_and_edits(), raw_edits()).prop_map(|((doc, edits_a), raw_b)| {
                let a = Changes::from_edits(&doc, edits_a).unwrap();
                let doc1 = a.apply(&doc).unwrap();
                let b = Changes::from_edits(&doc1, make_edits(&doc1, raw_b)).unwrap();
                (doc, a, b)
            })
        }

        /// Random edit "seeds": two positions and a replacement text each.
        /// They only become real edits once a document is known.
        fn raw_edits() -> impl Strategy<Value = Vec<(Index, Index, String)>> {
            prop::collection::vec((any::<Index>(), any::<Index>(), text(5)), 0..6)
        }

        fn make_edits(doc: &str, raw: Vec<(Index, Index, String)>) -> Vec<Edit> {
            let boundaries: Vec<usize> = char_boundaries(doc).collect();

            let mut points: Vec<usize> = raw
                .iter()
                .flat_map(|(a, b, _)| [*a.get(&boundaries), *b.get(&boundaries)])
                .collect();
            points.sort();

            points
                .chunks(2)
                .zip(raw)
                .map(|(p, (_, _, text))| Edit::new(p[0]..p[1], text))
                .collect()
        }

        /// All char boundaries of `doc`, including `doc.len()`.
        fn char_boundaries(doc: &str) -> impl Iterator<Item = usize> + '_ {
            doc.char_indices().map(|(i, _)| i).chain([doc.len()])
        }

        /// The model: apply edits straight to a `String`, last edit
        /// first, so earlier offsets are not shifted by later edits.
        fn apply_to_string(doc: &str, edits: &[Edit]) -> String {
            let mut s = doc.to_string();
            for e in edits.iter().rev() {
                s.replace_range(e.range.clone(), &e.text);
            }
            s
        }

        /// Checks the canonical-form invariants of `Changes`.
        fn check_canonical(cs: &Changes) -> Result<(), TestCaseError> {
            for op in cs.ops() {
                let empty = match op {
                    Retain(n) | Delete(n) => *n == 0,
                    Insert(t) => t.is_empty(),
                };
                prop_assert!(!empty, "empty op in {:?}", cs.ops());
            }
            for pair in cs.ops().windows(2) {
                let same_kind = std::mem::discriminant(&pair[0]) == std::mem::discriminant(&pair[1]);
                prop_assert!(!same_kind, "same-kind neighbours in {:?}", cs.ops());
                prop_assert!(
                    !matches!(pair, [Delete(_), Insert(_)]),
                    "Delete before Insert in {:?}",
                    cs.ops()
                );
            }
            Ok(())
        }

        proptest! {
            #[test]
            fn from_edits_then_apply_matches_model((doc, edits) in doc_and_edits()) {
                let expected = apply_to_string(&doc, &edits);
                let cs = Changes::from_edits(&doc, edits).unwrap();

                prop_assert_eq!(cs.len_before(), doc.len());
                prop_assert_eq!(cs.len_after(), expected.len());
                check_canonical(&cs)?;
                prop_assert_eq!(cs.apply(&doc), Ok(expected));
            }

            #[test]
            fn invert_undoes_apply((doc, edits) in doc_and_edits()) {
                let cs = Changes::from_edits(&doc, edits).unwrap();
                let new = cs.apply(&doc).unwrap();
                let inv = cs.invert(&doc).unwrap();

                // The inverse goes new → old, so the lengths swap.
                prop_assert_eq!(inv.len_before(), cs.len_after());
                prop_assert_eq!(inv.len_after(), cs.len_before());
                check_canonical(&inv)?;

                // Undo restores the old document exactly.
                prop_assert_eq!(inv.apply(&new), Ok(doc));

                // Inverting twice gives back the original change.
                prop_assert_eq!(inv.invert(&new), Ok(cs));
            }

            #[test]
            fn map_pos_stays_valid_and_ordered((doc, edits) in doc_and_edits()) {
                let cs = Changes::from_edits(&doc, edits).unwrap();
                let new = cs.apply(&doc).unwrap();

                for assoc in [Before, After] {
                    let mapped: Vec<usize> = char_boundaries(&doc)
                        .map(|p| cs.map_pos(p, assoc).unwrap())
                        .collect();
                    for &m in &mapped {
                        // Lands on a char boundary inside the new document.
                        prop_assert!(new.is_char_boundary(m), "{m} in {new:?}");
                    }
                    // Order is kept: cursors that were sorted stay sorted.
                    prop_assert!(mapped.is_sorted(), "{mapped:?}");
                }
            }

            #[test]
            fn after_keeps_the_char_under_the_cursor((doc, edits) in doc_and_edits()) {
                let cs = Changes::from_edits(&doc, edits.clone()).unwrap();
                let new = cs.apply(&doc).unwrap();

                for p in char_boundaries(&doc) {
                    if edits.iter().any(|e| e.range.contains(&p)) {
                        continue; // the char at p was deleted
                    }
                    let m = cs.map_pos(p, After).unwrap();
                    // Same char (or both at the end of the document).
                    prop_assert_eq!(doc[p..].chars().next(), new[m..].chars().next());
                }
            }

            #[test]
            fn assoc_only_matters_at_edits((doc, edits) in doc_and_edits()) {
                let cs = Changes::from_edits(&doc, edits.clone()).unwrap();

                for p in char_boundaries(&doc) {
                    let before = cs.map_pos(p, Before).unwrap();
                    let after = cs.map_pos(p, After).unwrap();
                    prop_assert!(before <= after);

                    let touched = edits.iter().any(|e| e.range.start <= p && p <= e.range.end);
                    if !touched {
                        prop_assert_eq!(before, after);
                    }
                }
            }

            #[test]
            fn compose_equals_applying_one_after_another((doc, a, b) in doc_and_two_changes()) {
                let ab = a.compose(&b).unwrap();
                let expected = b.apply(&a.apply(&doc).unwrap()).unwrap();

                prop_assert_eq!(ab.len_before(), a.len_before());
                prop_assert_eq!(ab.len_after(), b.len_after());
                check_canonical(&ab)?;
                prop_assert_eq!(ab.apply(&doc), Ok(expected));
            }

            #[test]
            fn inverses_compose_in_reverse_order((doc, a, b) in doc_and_two_changes()) {
                let doc1 = a.apply(&doc).unwrap();
                let doc2 = b.apply(&doc1).unwrap();
                let inv_a = a.invert(&doc).unwrap();
                let inv_b = b.invert(&doc1).unwrap();

                // Undo "a then b" = undo b, then undo a.
                let undo = inv_b.compose(&inv_a).unwrap();
                prop_assert_eq!(undo.apply(&doc2), Ok(doc.clone()));

                // Same effect as inverting the composed change.
                let ab = a.compose(&b).unwrap();
                prop_assert_eq!(ab.invert(&doc).unwrap().apply(&doc2), Ok(doc));
            }
        }
    }
}
