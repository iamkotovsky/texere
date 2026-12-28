//! Editing: inserts (into lanes, one add buffer per cursor), deletes,
//! and whole patches checked once, then applied.

use std::ops::Range;
use std::sync::Arc;


use super::node::{piece_metrics, Child, Entries, Node};
use super::PieceTree;
use crate::change::{ApplyError, Operation, Patch};
use crate::text::buffer::{Buffer, BufferId};
use crate::text::piece::Piece;
use crate::text::position::PositionError;

impl PieceTree {
    /// Insert `text` at byte `offset`.
    ///
    /// The text is appended to the add buffer of lane 0 (see `apply` for
    /// lanes), and a piece for it goes into the leaf at `offset` (see
    /// `Node::insert`). Every node on the way down grows by exactly the
    /// new text's metrics, so the summaries are updated on the way
    /// without recounting anything.
    ///
    /// A node that gets too many entries splits, and its parent takes the
    /// new sibling, which may make the parent split in turn, up to the
    /// root. If the root splits, the tree grows a level: a new
    /// root above the old root and its sibling. This is the only way
    /// the tree gets deeper, and it adds a level above *all* leaves at
    /// once, so they stay at the same depth.
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset; the
    /// tree is unchanged then.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), PositionError> {
        self.check_position(offset)?;
        self.insert_in_lane(offset, text, 0);
        Ok(())
    }

    /// `insert` without checking `offset`, appending the text to the add
    /// buffer of `lane`. The caller has checked that `offset` is a char
    /// boundary in the document: `insert` just before, `apply` for the
    /// whole patch at once (see there why that matters).
    pub(super) fn insert_in_lane(&mut self, offset: usize, text: &str, lane: usize) {
        debug_assert_eq!(self.check_position(offset), Ok(()));
        if text.is_empty() {
            return;
        }
        let buffer = self.lane_buffer(lane);
        let new = Piece::append(buffer, &mut self.buffers[buffer.index()], text);
        let added = piece_metrics(&new);
        self.metrics += added;
        let root = Arc::make_mut(&mut self.root);
        if let Some(sibling) = root.insert(offset, new, added, &self.buffers) {
            self.grow_root(sibling);
        }
    }

    /// Put a new root above the old root and `sibling`, the right half
    /// that split off it.
    ///
    /// ```text
    /// before:  root ─ sibling        after:      new root
    ///                                           /        \
    ///                                        root      sibling
    /// ```
    pub(super) fn grow_root(&mut self, sibling: Child) {
        let left = Child {
            metrics: self.metrics - sibling.metrics,
            // Take the old root out, leaving a placeholder for a moment.
            node: std::mem::replace(&mut self.root, Arc::new(Node::Leaf(Entries::new()))),
        };
        self.root = Arc::new(Node::Internal([left, sibling].into_iter().collect()));
    }

    /// Apply `patch` to this document, in place.
    ///
    /// Walks the operations front to back with `pos`, a position in the
    /// document *as edited so far*: everything before `pos` already
    /// matches the new document, everything after it is still old.
    ///
    /// ```text
    /// "hello world", Retain(5) Insert("!") Retain(6) Insert("!"):
    ///   Retain(5)    pos 0 → 5
    ///   Insert("!")  insert at 5, pos → 6     "hello! world"
    ///   Retain(6)    pos → 12
    ///   Insert("!")  insert at 12, pos → 13   "hello! world!"
    /// ```
    ///
    /// Each operation is one `insert` or `delete`, O(log n), so a change
    /// with k operations costs O(k · log n), not O(n) as rebuilding would.
    ///
    /// # Errors
    ///
    /// The same as [`Patch::apply`]: the change must be made for this
    /// document. Everything is checked before anything is modified, so
    /// on error nothing changes.
    ///
    /// # Lanes
    ///
    /// The k-th insert goes to the add buffer of lane k. With N cursors
    /// typing, each cursor then appends to its own buffer and its piece
    /// keeps growing, instead of N new pieces per keystroke.
    ///
    /// # Checked once
    ///
    /// `check_patch` checks every boundary of the patch up front, so the
    /// edits skip the checks `insert` and `delete` would repeat. Every
    /// check walks down from the root; with many cursors the checks of
    /// one pass have pushed the earlier leaves out of the cache before the
    /// next pass comes back to them, so repeating them cost much more
    /// than their instructions.
    ///
    /// The early checks stay valid while the patch is applied: everything
    /// before `pos` is new text whose ends are boundaries, everything
    /// after it is old text, checked in the old document.
    pub fn apply(&mut self, patch: &Patch) -> Result<(), ApplyError> {
        self.check_patch(patch)?;

        let mut pos = 0;
        let mut lane = 0;
        for op in patch.ops() {
            match op {
                Operation::Retain(n) => pos += n,
                Operation::Delete(n) => self.delete_unchecked(pos..pos + n),
                Operation::Insert(text) => {
                    self.insert_in_lane(pos, text, lane);
                    pos += text.len();
                    lane += 1;
                }
            }
        }
        Ok(())
    }

    /// Check that `patch` fits this document: the right length, and
    /// every Retain/Delete ends on a char boundary (in the old document).
    pub(super) fn check_patch(&self, patch: &Patch) -> Result<(), ApplyError> {
        if patch.len_before() != self.len() {
            return Err(ApplyError::LengthMismatch {
                expected: patch.len_before(),
                actual: self.len(),
            });
        }
        // The end of every Retain and Delete, in the old document.
        let ends = patch.ops().scan(0, |old, op| {
            if let Operation::Retain(n) | Operation::Delete(n) = op {
                *old += n;
                Some(Some(*old))
            } else {
                Some(None)
            }
        });
        match self.first_non_boundary(ends.flatten()) {
            Some(offset) => Err(ApplyError::NotCharBoundary(offset)),
            None => Ok(()),
        }
    }

    /// The add buffer of `lane`, creating lanes up to it if needed.
    pub(super) fn lane_buffer(&mut self, lane: usize) -> BufferId {
        while self.lanes.len() <= lane {
            let id = BufferId::new(self.buffers.len());
            self.buffers.push(Buffer::new(""));
            self.lanes.push(id);
        }
        self.lanes[lane]
    }

    /// Delete the bytes in `range`.
    ///
    /// Works in rounds: each round removes the part of the range that
    /// lies in one leaf (the leaf holding `range.start`), then the range
    /// shrinks by what was removed, until it is empty. Each round changes
    /// a single leaf, which keeps fixing the tree's shape simple.
    /// O(k · log n) for a range over k leaves.
    ///
    /// Merges can leave the root with a single child; then that child
    /// becomes the root (`shrink_root`), the only way the tree gets
    /// shallower. Like growing, it changes the depth of all leaves at once.
    ///
    /// # Errors
    ///
    /// `ReversedRange`, `OutOfBounds` or `NotCharBoundary`; the tree is
    /// unchanged then.
    pub fn delete(&mut self, range: Range<usize>) -> Result<(), PositionError> {
        self.check_range(&range)?;
        self.delete_unchecked(range);
        Ok(())
    }

    /// `delete` without checking `range`: the caller has checked that it
    /// is ordered and both ends are char boundaries in the document.
    pub(super) fn delete_unchecked(&mut self, range: Range<usize>) {
        debug_assert_eq!(self.check_range(&range), Ok(()));
        let Range { start, mut end } = range;
        while start < end {
            let root = Arc::make_mut(&mut self.root);
            let (removed, sibling) = root.delete(start, end, &self.buffers);
            self.metrics -= removed;
            end -= removed.bytes;
            if let Some(sibling) = sibling {
                self.grow_root(sibling); // after the metrics update: it uses them
            } else {
                self.shrink_root();
            }
        }
    }

    /// While the root is an internal node with a single child, make that
    /// child the root. (Cloning the `Arc` is cheap; the old root is
    /// dropped.)
    pub(super) fn shrink_root(&mut self) {
        loop {
            let only_child = match &*self.root {
                Node::Internal(children) if children.len() == 1 => Arc::clone(&children[0].node),
                _ => return,
            };
            self.root = only_child;
        }
    }
}
