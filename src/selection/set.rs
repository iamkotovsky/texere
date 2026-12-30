//! `SelectionSet`: the selections of a document, sorted, merged where
//! they meet, one of them primary.

use std::slice;

use super::Selection;
use crate::change::{Assoc, Patch};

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
/// Selections that collide are merged (see `normalized`):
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

    /// Add `selection` as the new primary, e.g. a cursor after an
    /// alt+click; if it collides with others, they merge, and the merged
    /// selection is the primary.
    pub fn add(&mut self, selection: Selection) {
        let others = std::mem::take(&mut self.selections);
        *self = Self::new(selection, others);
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

    /// An empty set, which no other constructor makes: only a stand-in
    /// overwritten before anyone sees it, by the command engine or by
    /// history's open group. Allocates nothing, and counts for no bytes
    /// in history's size.
    pub(crate) fn placeholder() -> Self {
        Self { selections: Vec::new(), primary: 0 }
    }
}

/// `for s in &set`, in document order, like `iter`.
impl<'a> IntoIterator for &'a SelectionSet {
    type Item = &'a Selection;
    type IntoIter = slice::Iter<'a, Selection>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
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
