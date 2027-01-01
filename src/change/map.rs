//! Mapping positions through a patch.

use super::{Operation, Patch};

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
    /// Stay before text inserted at the position.
    Before,
    /// Move past text inserted at the position.
    After,
}

impl Patch {
    /// Map a position in the old document to the new document.
    ///
    /// - before or after all edits: shifted by what was inserted and
    ///   deleted before it,
    /// - inside deleted text: moves to the end of the replacement,
    /// - exactly at inserted text: `assoc` decides which side.
    ///
    /// Returns `None` if `pos > self.len_before()`.
    #[must_use = "returns the mapped position"]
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
        self.map_sorted(positions.iter_mut().map(|pos| (pos, assoc)));
        Some(())
    }

    /// The walk of `map_positions`, each position with its own `Assoc`:
    /// a selection's starts and ends, in order, mapped in place. The
    /// positions must be ascending and none past `len_before()` (not
    /// checked here); at one position, `Before` ones come first.
    pub(crate) fn map_sorted<'p>(&self, positions: impl Iterator<Item = (&'p mut usize, Assoc)>) {
        let mut old = 0; // start of the current op in the old document
        let mut new = 0; // start of the current op in the new document
        // The positions not mapped yet; the first one is the next to map.
        let mut rest = positions.peekable();
        for op in self.ops() {
            match op {
                Operation::Retain(n) => {
                    // Map every position inside this op, then move on.
                    while let Some((pos, _)) = rest.next_if(|(pos, _)| **pos < old + n) {
                        *pos = new + (*pos - old);
                    }
                    old += n;
                    new += n;
                }
                Operation::Delete(n) => {
                    while let Some((pos, _)) = rest.next_if(|(pos, _)| **pos < old + n) {
                        *pos = new;
                    }
                    old += n;
                }
                Operation::Insert(text) => {
                    while let Some((pos, _)) = rest.next_if(|(pos, assoc)| **pos == old && *assoc == Assoc::Before) {
                        *pos = new;
                    }
                    new += text.len();
                }
            }
        }
        // Whatever is left is the end of the document.
        for (pos, _) in rest {
            *pos = new;
        }
    }
}
