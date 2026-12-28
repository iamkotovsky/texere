//! Composing two patches into one.

use super::{ApplyError, Operation, Patch};

impl Patch {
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
    ///
    /// Text that `self` only retains can't be checked: `compose` never
    /// sees the documents. If `other` splits a char there, the result
    /// fails when it is applied.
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
}
