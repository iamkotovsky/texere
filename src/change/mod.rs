//! Changes to a document, as a [`Patch`].
//!
//! `Patch` turns one document version into the next. It is stored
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

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::slice;

mod source;

pub use source::TextSource;

/// One step of a `Patch`, walking the old document from start to end,
/// as [`Patch::ops`] hands it out. The inserted text is borrowed from
/// the `Patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation<'a> {
    /// Copy the next `n` bytes of the old document unchanged.
    Retain(usize),
    /// Skip the next `n` bytes of the old document: they are removed.
    Delete(usize),
    /// Write this text into the new document; consumes nothing of the old.
    Insert(&'a str),
}

/// How a `Patch` stores an operation: an `Insert` keeps only the
/// length of its text, which is the next part of `Patch::text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Retain(usize),
    Delete(usize),
    Insert(usize),
}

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
    pub range: Range<usize>,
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
/// - `text` = the texts of the `Insert`s, in order, one after another.
///
/// All inserted text lives in one `String`, not one per `Insert`: a
/// keystroke with N cursors makes one allocation, not N, and the ops
/// are small, plain values (16 bytes, no pointer to follow).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch {
    ops: Vec<Op>,
    text: String,
    len_before: usize,
    len_after: usize,
}

impl Patch {
    /// An empty `Patch`. Grow it with `retain`, `delete` and `insert`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a change for `doc` from an edit list.
    ///
    /// Edits use offsets in `doc` (the old document) and must be sorted
    /// and non-overlapping. Touching is fine: `3..5` followed by `5..5`.
    /// Several inserts at the same offset are applied in the given order.
    ///
    /// `doc` is any [`TextSource`]: a `&str`, or a text type, which saves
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

    /// Length in bytes of the document this change applies to.
    pub fn len_before(&self) -> usize {
        self.len_before
    }

    /// Length in bytes of the document this change produces.
    pub fn len_after(&self) -> usize {
        self.len_after
    }

    /// Does this change leave the document as it is? In canonical form
    /// that means no operations at all (an empty document) or a single
    /// `Retain`. O(1).
    ///
    /// It checks what the change *is*, not what it does: replacing "a"
    /// with "a" (`Insert("a") Delete(1)`) is not the identity, though the
    /// text stays the same. For an editor that is right: the user made
    /// that edit.
    pub fn is_identity(&self) -> bool {
        matches!(self.ops.as_slice(), [] | [Op::Retain(_)])
    }

    /// Roughly the bytes this patch keeps besides its own struct: its ops
    /// and its inserted text.
    pub fn size(&self) -> usize {
        self.ops.len() * std::mem::size_of::<Op>() + self.text.len()
    }

    /// The operations, in canonical form (see [`Patch`]).
    pub fn ops(&self) -> Ops<'_> {
        Ops {
            ops: self.ops.iter(),
            text: &self.text,
        }
    }

    /// Keep the next `n` bytes unchanged.
    pub fn retain(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        self.len_after += n;
        match self.ops.last_mut() {
            Some(Op::Retain(last)) => *last += n,
            _ => self.ops.push(Op::Retain(n)),
        }
    }

    /// Remove the next `n` bytes.
    pub fn delete(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        match self.ops.last_mut() {
            Some(Op::Delete(last)) => *last += n,
            _ => self.ops.push(Op::Delete(n)),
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
            Some(Op::Delete(_)) => self.ops.len() - 1,
            _ => self.ops.len(),
        };

        // Only a Delete can follow `at`, so this Insert is the last one
        // and its text goes at the end of `self.text`, keeping op order.
        self.text.push_str(text);
        // Merge with an Insert right before that position.
        if at > 0
            && let Op::Insert(prev) = &mut self.ops[at - 1]
        {
            *prev += text.len();
            return;
        }
        self.ops.insert(at, Op::Insert(text.len()));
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
        for op in self.ops() {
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

    /// Map many positions at once, in place: the same as calling
    /// [`map_pos`](Self::map_pos) on each, but in one walk over the ops.
    ///
    /// `positions` must be sorted (ascending; duplicates are fine), as
    /// cursors in document order are. Then the walk never has to go back:
    /// every position after the current one lies further on, so `old`
    /// and `new` are already right for it. That makes it O(ops + positions)
    /// where `map_pos` on each is O(ops × positions).
    ///
    /// ```text
    /// ops:        Retain(2)  Insert("x")  Retain(3)  Insert("x")  Retain(3)
    /// positions:  [2, 5], After
    ///   Retain(2)   nothing inside it (2 is not < 2)       old 2, new 2
    ///   Insert      2 sticks After: step past "x"          new 3
    ///   Retain(3)   2 is inside → 3 + (2 - 2) = 3;
    ///               5 is not                               old 5, new 6
    ///   Insert      5 sticks After                         new 7
    ///   Retain(3)   5 is inside → 7 + (5 - 5) = 7
    /// result:     [3, 7]
    /// ```
    ///
    /// Returns `None`, leaving `positions` unchanged, if any position is
    /// past `self.len_before()`. Unsorted positions give wrong results
    /// (and panic in debug builds).
    #[must_use]
    pub fn map_positions(&self, positions: &mut [usize], assoc: Assoc) -> Option<()> {
        // Check everything first, so an error leaves nothing half-mapped.
        if positions.iter().any(|&pos| pos > self.len_before) {
            return None;
        }
        debug_assert!(positions.is_sorted(), "positions must be sorted");

        let mut old = 0; // start of the current op in the old document
        let mut new = 0; // start of the current op in the new document
        // The positions not mapped yet; the first one is the next to map.
        let mut rest = positions.iter_mut().peekable();
        for op in self.ops() {
            match op {
                Operation::Retain(n) => {
                    // Map every position inside this op, then move on.
                    while let Some(pos) = rest.next_if(|pos| **pos < old + n) {
                        *pos = new + (*pos - old);
                    }
                    old += n;
                    new += n;
                }
                Operation::Delete(n) => {
                    while let Some(pos) = rest.next_if(|pos| **pos < old + n) {
                        *pos = new;
                    }
                    old += n;
                }
                Operation::Insert(text) => {
                    if assoc == Assoc::Before {
                        while let Some(pos) = rest.next_if(|pos| **pos == old) {
                            *pos = new;
                        }
                    }
                    new += text.len();
                }
            }
        }
        // Whatever is left is the end of the document.
        for pos in rest {
            *pos = new;
        }
        Some(())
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
    pub fn compose(&self, other: &Self) -> Result<Self, ApplyError> {
        if self.len_after != other.len_before {
            return Err(ApplyError::LengthMismatch {
                expected: other.len_before,
                actual: self.len_after,
            });
        }
        let mut out = Self::new();
        let mut a_ops = self.ops();
        let mut b_ops = other.ops();
        let mut a = a_ops.next();
        let mut b = b_ops.next();
        let mut mid = 0; // position in doc1

        loop {
            match (a, b) {
                (None, None) => break,

                // Text deleted by `self` never reaches doc1, so `other`
                // can't see it: the delete goes straight to the result.
                (Some(Operation::Delete(n)), _) => {
                    out.delete(n);
                    a = a_ops.next();
                }
                // Text inserted by `other` doesn't consume doc1.
                (_, Some(Operation::Insert(s))) => {
                    out.insert(s);
                    b = b_ops.next();
                }

                // Both ops cover a stretch of doc1. Handle the shorter
                // length `k`, keep the rest of the longer op for later.
                (Some(pa), Some(pb)) => {
                    let k = pa.len().min(pb.len());
                    if let Operation::Insert(s) = pa
                        && !s.is_char_boundary(k)
                    {
                        return Err(ApplyError::NotCharBoundary(mid + k));
                    }
                    match (pa, pb) {
                        (Operation::Retain(_), Operation::Retain(_)) => out.retain(k),
                        (Operation::Retain(_), Operation::Delete(_)) => out.delete(k),
                        (Operation::Insert(s), Operation::Retain(_)) => out.insert(&s[..k]),
                        (Operation::Insert(_), Operation::Delete(_)) => {} // inserted, then deleted: nothing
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

/// The operations of a `Patch`, in order (see [`Patch::ops`]).
#[derive(Debug, Clone)]
pub struct Ops<'a> {
    ops: slice::Iter<'a, Op>,
    /// The text of the `Insert`s not handed out yet.
    text: &'a str,
}

impl<'a> Iterator for Ops<'a> {
    type Item = Operation<'a>;

    fn next(&mut self) -> Option<Operation<'a>> {
        Some(match *self.ops.next()? {
            Op::Retain(n) => Operation::Retain(n),
            Op::Delete(n) => Operation::Delete(n),
            Op::Insert(len) => {
                let (text, rest) = self.text.split_at(len);
                self.text = rest;
                Operation::Insert(text)
            }
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.ops.size_hint()
    }
}

impl ExactSizeIterator for Ops<'_> {}

/// Used by `compose`, which consumes operations piece by piece: a
/// borrowed insert text makes splitting one free.
impl Operation<'_> {
    fn len(self) -> usize {
        match self {
            Operation::Retain(n) | Operation::Delete(n) => n,
            Operation::Insert(s) => s.len(),
        }
    }

    /// The part left after consuming `k` bytes, or `None` if nothing is.
    fn skip(self, k: usize) -> Option<Self> {
        let rest = match self {
            Operation::Retain(n) => Operation::Retain(n - k),
            Operation::Delete(n) => Operation::Delete(n - k),
            Operation::Insert(s) => Operation::Insert(&s[k..]),
        };
        (rest.len() > 0).then_some(rest)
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

/// A change doesn't fit what it is used with: the document it is applied
/// to or inverted against, or the change it is composed with. Returned
/// by `Patch::apply`, `invert`, `compose`, and the text structures'
/// `apply` (`PieceTree::apply`, `PieceTable::apply`).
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

#[cfg(test)]
mod tests;
