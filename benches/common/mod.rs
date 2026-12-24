//! What the benchmarks share: one small interface over every text
//! structure they compare, texere's and others' (ropey, crop), so that
//! each workload is written once and runs on all of them.
//!
//! A directory with a `mod.rs` (not a `main.rs`) is not a benchmark of
//! its own: the benchmark files include it with `mod common;`.

#![allow(dead_code)] // each benchmark file uses only part of it

use std::ops::Range;

use texere::change::{Operation, Patch, TextSource};
use texere::text::{PieceTable, PieceTree};

/// A text structure as the benchmarks use it. Offsets are bytes.
///
/// Ropey indexes by chars, not bytes; the benchmark documents are ASCII,
/// where the two are the same, so ropey gets byte offsets directly
/// instead of paying for a conversion texere wouldn't need.
pub trait Doc: TextSource + Sized {
    /// The name in benchmark IDs: `insert/tree/1000`, `insert/ropey/1000`.
    const NAME: &'static str;

    fn from_str(text: &str) -> Self;
    fn insert(&mut self, offset: usize, text: &str);
    fn delete(&mut self, range: Range<usize>);
    /// Line and byte column of `offset`.
    fn point(&self, offset: usize) -> (usize, usize);
    /// Hand every chunk of the text to `f`, in order.
    fn for_each_chunk(&self, f: impl FnMut(&str));
    /// Apply `patch`, made for the current text.
    fn apply(&mut self, patch: &Patch);
}

impl Doc for PieceTable {
    const NAME: &'static str = "table";

    fn from_str(text: &str) -> Self {
        PieceTable::from_str(text)
    }
    fn insert(&mut self, offset: usize, text: &str) {
        PieceTable::insert(self, offset, text).unwrap();
    }
    fn delete(&mut self, range: Range<usize>) {
        PieceTable::delete(self, range).unwrap();
    }
    fn point(&self, offset: usize) -> (usize, usize) {
        let point = self.offset_to_point(offset).unwrap();
        (point.line, point.byte_col)
    }
    fn for_each_chunk(&self, f: impl FnMut(&str)) {
        self.chunks().for_each(f);
    }
    fn apply(&mut self, patch: &Patch) {
        PieceTable::apply(self, patch).unwrap();
    }
}

impl Doc for PieceTree {
    const NAME: &'static str = "tree";

    fn from_str(text: &str) -> Self {
        PieceTree::from_str(text)
    }
    fn insert(&mut self, offset: usize, text: &str) {
        PieceTree::insert(self, offset, text).unwrap();
    }
    fn delete(&mut self, range: Range<usize>) {
        PieceTree::delete(self, range).unwrap();
    }
    fn point(&self, offset: usize) -> (usize, usize) {
        let point = self.offset_to_point(offset).unwrap();
        (point.line, point.byte_col)
    }
    fn for_each_chunk(&self, f: impl FnMut(&str)) {
        self.chunks().for_each(f);
    }
    fn apply(&mut self, patch: &Patch) {
        PieceTree::apply(self, patch).unwrap();
    }
}

/// Apply `patch` with plain inserts and deletes, walking its operations
/// front to back, the way an editor built on a rope applies a change.
fn apply_by_ops(doc: &mut impl Doc, patch: &Patch) {
    let mut pos = 0;
    for op in patch.ops() {
        match op {
            Operation::Retain(n) => pos += n,
            Operation::Delete(n) => doc.delete(pos..pos + n),
            Operation::Insert(text) => {
                doc.insert(pos, text);
                pos += text.len();
            }
        }
    }
}

/// Is `offset` the start of a char, given the byte there? UTF-8
/// continuation bytes look like `0b10xx_xxxx`.
fn starts_char(byte: u8) -> bool {
    byte & 0b1100_0000 != 0b1000_0000
}

/// Ropey (used by the Helix editor): a B-tree rope, text in its leaves.
pub struct Ropey(pub ropey::Rope);

impl TextSource for Ropey {
    fn len(&self) -> usize {
        self.0.len_bytes()
    }
    fn is_char_boundary(&self, offset: usize) -> bool {
        offset == self.0.len_bytes() || (offset < self.0.len_bytes() && starts_char(self.0.byte(offset)))
    }
    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        self.0.byte_slice(range).chunks().for_each(|chunk| out.push_str(chunk));
    }
}

impl Doc for Ropey {
    const NAME: &'static str = "ropey";

    fn from_str(text: &str) -> Self {
        Ropey(ropey::Rope::from_str(text))
    }
    fn insert(&mut self, offset: usize, text: &str) {
        self.0.insert(offset, text); // ASCII: chars are bytes
    }
    fn delete(&mut self, range: Range<usize>) {
        self.0.remove(range);
    }
    fn point(&self, offset: usize) -> (usize, usize) {
        let line = self.0.byte_to_line(offset);
        (line, offset - self.0.line_to_byte(line))
    }
    fn for_each_chunk(&self, f: impl FnMut(&str)) {
        self.0.chunks().for_each(f);
    }
    fn apply(&mut self, patch: &Patch) {
        apply_by_ops(self, patch);
    }
}

/// crop: a B-tree rope with byte offsets, text in its leaves.
pub struct Crop(pub crop::Rope);

impl TextSource for Crop {
    fn len(&self) -> usize {
        self.0.byte_len()
    }
    fn is_char_boundary(&self, offset: usize) -> bool {
        offset <= self.0.byte_len() && self.0.is_char_boundary(offset)
    }
    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        self.0.byte_slice(range).chunks().for_each(|chunk| out.push_str(chunk));
    }
}

impl Doc for Crop {
    const NAME: &'static str = "crop";

    fn from_str(text: &str) -> Self {
        Crop(crop::Rope::from(text))
    }
    fn insert(&mut self, offset: usize, text: &str) {
        self.0.insert(offset, text);
    }
    fn delete(&mut self, range: Range<usize>) {
        self.0.delete(range);
    }
    fn point(&self, offset: usize) -> (usize, usize) {
        let line = self.0.line_of_byte(offset);
        (line, offset - self.0.byte_of_line(line))
    }
    fn for_each_chunk(&self, f: impl FnMut(&str)) {
        self.0.chunks().for_each(f);
    }
    fn apply(&mut self, patch: &Patch) {
        apply_by_ops(self, patch);
    }
}
