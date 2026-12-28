//! Multi-cursor selections: `Selection { anchor, head, goal }` and a sorted,
//! non-overlapping `SelectionSet`, mapped through `Patch`.

use std::ops::Range;
use std::slice;

use crate::change::{Assoc, Edit, Patch};

/// A selected range of the document, or a cursor when it is empty, in
/// byte offsets.
///
/// The two ends have different roles:
///
/// - `anchor`: where the selection started; it stays put while the
///   selection is extended (shift + arrow keys).
/// - `head`: the end that moves, where the caret is drawn.
///
/// ```text
/// "hello world"
///   { anchor: 2, head: 7 }   he[llo w]orld   caret at 7 (forward)
///   { anchor: 7, head: 2 }   he[llo w]orld   caret at 2 (backward)
///   { anchor: 4, head: 4 }   hell|o world    a cursor
/// ```
///
/// Both cover the same text, but extending them goes different ways:
/// shift + left shrinks the forward one and grows the backward one.
///
/// The fields are public: any two offsets make a selection. Whether
/// they fit a document (in bounds, on char boundaries) is up to the
/// document, which knows the text; a selection doesn't.
///
/// # The goal column
///
/// Moving up and down keeps a cursor in the column it *wanted*, not the
/// one a short line pushed it to:
///
/// ```text
/// "a long line|"     ↓   "short|"     ↓   "another long| line"
///  column 11              column 5         column 11 again
/// ```
///
/// That column is `goal`, set by the first vertical move and kept by
/// the next ones. It is an intention, not a place in the text, so
/// nothing can map it: every edit forgets it (a mapped selection has
/// none), so does a merge (two cursors that ran into each other have no
/// one goal), and so does any selection built anew (a click, a move left
/// or right). It is part of `==`: a cursor with a goal moves differently
/// from one without.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// The column vertical movement aims for; `None` when no vertical
    /// movement is going on. Counted in chars from the line start.
    pub goal: Option<usize>,
}

impl Selection {
    /// The selection from `anchor` to `head`, in that direction.
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal: None }
    }

    /// A cursor at `pos`: an empty selection, anchor and head together.
    pub fn cursor(pos: usize) -> Self {
        Self::new(pos, pos)
    }

    /// This selection aiming for column `goal` when moving up and down.
    pub fn with_goal(self, goal: usize) -> Self {
        Self { goal: Some(goal), ..self }
    }

    /// The left end, whichever of anchor and head it is.
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// The right end, whichever of anchor and head it is.
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// The selected bytes, `start()..end()`: what typing replaces.
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// The number of selected bytes; 0 for a cursor.
    // No `is_empty` next to it, as clippy asks: an empty selection is a
    // cursor, and `is_cursor` says so in the editor's words.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.end() - self.start()
    }

    /// Is this a cursor (nothing selected)?
    pub fn is_cursor(&self) -> bool {
        self.anchor == self.head
    }

    /// Does the head come before the anchor (caret at the left end)? A
    /// cursor is not backward.
    pub fn is_backward(&self) -> bool {
        self.head < self.anchor
    }

    /// This selection in the document after `patch`, or `None` if it
    /// reaches past the document `patch` was made for.
    ///
    /// Text inserted exactly at an edge stays *outside* the selection: a
    /// selection keeps the text the user chose, and only changes when
    /// that text changes. So the start maps `After` the insert and the
    /// end `Before` it. A cursor maps `After`, so it moves past text
    /// typed at it.
    ///
    /// ```text
    /// "hello world", he[llo] world (2..5)
    ///   insert "X" at 2:           heX[llo] world   3..6
    ///   insert "X" at 5:           he[llo]X world   2..5
    ///   insert "X" at 3:           he[lXlo] world   2..6   (inside: grows)
    ///   type "x" over "llo":       hex| world       cursor at 3
    /// ```
    ///
    /// Typing over a selection needs no special case: the patch is
    /// `Retain(2) Insert("x") Delete(3)` (an insert comes before the
    /// delete next to it), the start sticks after the "x", and the end,
    /// at the end of deleted text, lands after the replacement too. The
    /// ends can never cross: an insert only moves positions at or after
    /// it, and deleted text collapses onto one point.
    ///
    /// The direction is kept, unless the selection collapses to a cursor.
    pub fn map(&self, patch: &Patch) -> Option<Self> {
        if self.is_cursor() {
            return patch.map_pos(self.head, Assoc::After).map(Self::cursor);
        }
        let start = patch.map_pos(self.start(), Assoc::After)?;
        let end = patch.map_pos(self.end(), Assoc::Before)?;
        debug_assert!(start <= end, "mapped ends crossed: {start} > {end}");
        Some(if self.is_backward() {
            Self::new(end, start)
        } else {
            Self::new(start, end)
        })
    }
}

/// All selections of a document: one per cursor, at least one.
///
/// Invariants, kept by every method:
///
/// - never empty: an editor always has a cursor somewhere;
/// - sorted by position, and no two selections conflict, so typing at
///   all of them is a valid edit list for `Patch::from_edits`;
/// - one of them is the primary selection: the one the view follows,
///   the one that stays when the other cursors are dropped.
///
/// # Merging
///
/// Selections that collide are merged (see `normalize`):
///
/// ```text
/// cursors at the same place:      ab|cd + ab|cd     → ab|cd
/// overlapping selections:         he[llo w]orld + hell[o wor]ld
///                                                   → he[llo wor]ld
/// a cursor inside or at an edge:  he[llo]| world    → he[llo] world
/// ```
///
/// Two selections that only touch stay apart (`he[llo][ wo]rld`): the
/// user may have chosen two neighbouring things on purpose, and typing
/// replaces each of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionSet {
    selections: Vec<Selection>,
    /// Index of the primary selection in `selections`.
    primary: usize,
}

impl SelectionSet {
    /// A set of one selection, which is the primary.
    pub fn single(selection: Selection) -> Self {
        Self {
            selections: vec![selection],
            primary: 0,
        }
    }

    /// The set of `primary` and `others`, sorted and with collisions
    /// merged. If `primary` merges with others, the merged selection is
    /// the primary.
    ///
    /// Taking the primary on its own, not as an index into a list, makes
    /// an empty set or a primary pointing nowhere impossible.
    pub fn new(primary: Selection, others: impl IntoIterator<Item = Selection>) -> Self {
        let marked = std::iter::once((primary, true)).chain(others.into_iter().map(|s| (s, false)));
        Self::normalized(marked.collect())
    }

    /// The primary selection.
    pub fn primary(&self) -> Selection {
        self.selections[self.primary]
    }

    /// The position of the primary selection in `iter()`.
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// The selections in document order.
    pub fn iter(&self) -> slice::Iter<'_, Selection> {
        self.selections.iter()
    }

    /// The selections in document order, as a slice.
    pub fn as_slice(&self) -> &[Selection] {
        &self.selections
    }

    /// The number of selections; at least 1.
    // No `is_empty`, as clippy asks: a set is never empty.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.selections.len()
    }

    /// Every selection changed by `f`, then merged where they now
    /// collide; the primary stays primary (or the selection it merged
    /// into). For changes that don't come from a patch: snapping to valid
    /// positions, moving cursors.
    #[inline]
    pub fn transform(&self, mut f: impl FnMut(Selection) -> Selection) -> Self {
        let marked = self.selections.iter().enumerate().map(|(i, s)| (f(*s), i == self.primary));
        Self::normalized(marked.collect())
    }

    /// Typing `text` at every selection, as an edit list for
    /// `Patch::from_edits`: each selection's text is replaced by `text`,
    /// each cursor gets it inserted.
    ///
    /// ```text
    /// "ab|cd [ef]", edits("!")  →  [2..2 → "!", 5..7 → "!"]
    /// applied:                     "ab!cd !"
    /// ```
    ///
    /// Always a valid list: the set is sorted and has no overlaps, which
    /// is what `from_edits` asks for (touching edits are fine). Mapping
    /// the set through the resulting patch leaves a cursor after every
    /// copy of `text` (see `map`). An empty `text` deletes every
    /// selection's text.
    pub fn edits<'a>(&self, text: &'a str) -> impl Iterator<Item = Edit<'a>> {
        self.selections.iter().map(move |s| Edit::new(s.range(), text))
    }

    /// The set in the document after `patch`: every selection mapped as
    /// `Selection::map` does (text inserted at an edge stays outside, a
    /// cursor moves past text typed at it), then merged where they now
    /// collide, e.g. two cursors whose text in between was deleted.
    /// `None` if a selection reaches past the document `patch` was made
    /// for.
    ///
    /// One walk over the patch for all starts and one for all ends
    /// (`Patch::map_positions`): O(selections + operations), not
    /// O(selections × operations) as mapping each selection would be.
    /// The set is sorted without overlaps, so its starts are ascending,
    /// and so are its ends. A cursor is a single position and goes with
    /// the starts, which map `After`.
    pub fn map(&self, patch: &Patch) -> Option<Self> {
        let mut starts: Vec<usize> = self.selections.iter().map(Selection::start).collect();
        let mut ends: Vec<usize> = self
            .selections
            .iter()
            .filter(|s| !s.is_cursor())
            .map(Selection::end)
            .collect();
        patch.map_positions(&mut starts, Assoc::After)?;
        patch.map_positions(&mut ends, Assoc::Before)?;

        let mut ends = ends.into_iter();
        let marked = self.selections.iter().zip(starts).enumerate().map(|(i, (old, start))| {
            let new = if old.is_cursor() {
                Selection::cursor(start)
            } else {
                let end = ends.next().expect("one end per non-cursor selection");
                if old.is_backward() {
                    Selection::new(end, start)
                } else {
                    Selection::new(start, end)
                }
            };
            (new, i == self.primary)
        });
        Some(Self::normalized(marked.collect()))
    }

    /// The set of `marked` selections (`true` marks the primary; exactly
    /// one is marked): sorted, then merged left to right.
    ///
    /// A selection merges into the one before it (the result of earlier
    /// merges, so merges can chain) when they overlap, or when they touch
    /// and either is a cursor:
    ///
    /// ```text
    /// b.start < a.end                                 share a byte
    /// b.start == a.end and (a or b is a cursor)       a cursor at an edge,
    ///                                                 or two cursors together
    /// ```
    ///
    /// Two non-empty selections that only touch stay apart.
    fn normalized(mut marked: Vec<(Selection, bool)>) -> Self {
        debug_assert_eq!(marked.iter().filter(|(_, p)| *p).count(), 1);
        // Stable, by start then end: a cursor comes before a selection
        // starting at the same place.
        marked.sort_by_key(|(s, _)| (s.start(), s.end()));

        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(marked.len());
        for (b, b_primary) in marked {
            match merged.last_mut() {
                Some((a, a_primary)) if collide(*a, b) => {
                    *a = merge(*a, b);
                    *a_primary |= b_primary;
                }
                _ => merged.push((b, b_primary)),
            }
        }
        let primary = merged.iter().position(|(_, p)| *p).expect("one selection is primary");
        Self {
            selections: merged.into_iter().map(|(s, _)| s).collect(),
            primary,
        }
    }
}

impl SelectionSet {
    /// An empty set, which no other constructor makes: only a stand-in
    /// the command engine overwrites before anyone sees it. Allocates
    /// nothing.
    pub(crate) fn placeholder() -> Self {
        Self { selections: Vec::new(), primary: 0 }
    }
}

impl Default for SelectionSet {
    /// A cursor at 0: the selections of a new document.
    fn default() -> Self {
        Self::single(Selection::cursor(0))
    }
}

/// Must `b` merge into `a`? `a` starts no later than `b`.
fn collide(a: Selection, b: Selection) -> bool {
    b.start() < a.end() || (b.start() == a.end() && (a.is_cursor() || b.is_cursor()))
}

/// `a` and `b` (colliding, `a` starting no later) as one selection. A
/// cursor disappears into the other selection, which keeps its anchor
/// and head; two selections become their union, pointing the way `a`
/// points. Either way without a goal: the two may have aimed for
/// different columns.
fn merge(a: Selection, b: Selection) -> Selection {
    let merged = if a.is_cursor() {
        b // a is at b's start (or both are the same cursor)
    } else if b.is_cursor() {
        a
    } else {
        let (start, end) = (a.start(), a.end().max(b.end()));
        if a.is_backward() {
            Selection::new(end, start)
        } else {
            Selection::new(start, end)
        }
    };
    Selection { goal: None, ..merged }
}

#[cfg(test)]
mod tests;
