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

mod apply;
mod compose;
mod edit;
mod error;
mod map;
mod source;

pub use edit::Edit;
pub use error::{ApplyError, EditError};
pub use map::Assoc;
pub use source::TextSource;

use std::slice;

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

// `Patch::size` counts 16 bytes per op, and the docs promise ops stay
// small, plain values: make sure they do.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Op>() == 16);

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

    /// All the text the patch inserts, in order: the inserts one after
    /// another. For an inverse, the text its patch deleted.
    pub(crate) fn inserted(&self) -> &str {
        &self.text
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

#[cfg(test)]
mod tests;
