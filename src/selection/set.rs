//! `Selection`: the regions of a selection, sorted, merged where
//! they meet, one of them primary.

use std::slice;

use super::Region;
use crate::change::{Assoc, Patch};

/// What is selected in a document: one or more regions, one per cursor
/// or selected range. One region is a single caret.
///
/// Invariants, kept by every method:
///
/// - never empty: an editor always has a cursor somewhere;
/// - sorted by position, and no two regions conflict, so typing at
///   all of them is a valid edit list for `Patch::from_edits`;
/// - one of them is the primary region: the one the view follows,
///   the one that stays when the other cursors are dropped.
///
/// # Merging
///
/// Regions that collide are merged (see `normalized`):
///
/// ```text
/// cursors at the same place:      ab|cd + ab|cd     → ab|cd
/// overlapping regions:            he[llo w]orld + hell[o wor]ld
///                                                   → he[llo wor]ld
/// a cursor inside or at an edge:  he[llo]| world    → he[llo] world
/// ```
///
/// Two regions that only touch stay apart (`he[llo][ wo]rld`): the
/// user may have chosen two neighbouring things on purpose, and typing
/// replaces each of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    regions: Regions,
    /// Index of the primary region in `regions`.
    primary: usize,
}

/// The regions of a selection. One region, the single caret almost
/// every selection is, is kept inline: making, cloning (every history
/// step holds two selections) and dropping it never touch the heap.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Regions {
    One(Region),
    /// Two or more; empty only in a placeholder.
    Many(Vec<Region>),
}

impl Selection {
    /// A selection of one region, which is the primary.
    pub fn single(region: Region) -> Self {
        Self {
            regions: Regions::One(region),
            primary: 0,
        }
    }

    /// A cursor at `pos`: a selection of one empty region.
    pub fn cursor(pos: usize) -> Self {
        Self::single(Region::cursor(pos))
    }

    /// A selection of one region, from `anchor` to `head`.
    pub fn new(anchor: usize, head: usize) -> Self {
        Self::single(Region::new(anchor, head))
    }

    /// The selection of `primary` and `others`, sorted and with collisions
    /// merged. If `primary` merges with others, the merged region is
    /// the primary.
    ///
    /// Taking the primary on its own, not as an index into a list, makes
    /// an empty set or a primary pointing nowhere impossible.
    pub fn from_regions(primary: Region, others: impl IntoIterator<Item = Region>) -> Self {
        let marked = std::iter::once((primary, true)).chain(others.into_iter().map(|s| (s, false)));
        Self::normalized(marked.collect())
    }

    /// Add `region` as the new primary, e.g. a cursor after an
    /// alt+click; if it collides with others, they merge, and the merged
    /// region is the primary.
    pub fn add(&mut self, region: Region) {
        *self = Self::from_regions(region, self.iter().copied());
    }

    /// The primary region.
    pub fn primary(&self) -> Region {
        self.as_slice()[self.primary]
    }

    /// The position of the primary region in `iter()`.
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// The regions in document order.
    pub fn iter(&self) -> slice::Iter<'_, Region> {
        self.as_slice().iter()
    }

    /// The regions in document order, as a slice.
    pub fn as_slice(&self) -> &[Region] {
        match &self.regions {
            Regions::One(region) => slice::from_ref(region),
            Regions::Many(regions) => regions,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [Region] {
        match &mut self.regions {
            Regions::One(region) => slice::from_mut(region),
            Regions::Many(regions) => regions,
        }
    }

    /// Sorted by start, and no two neighbours collide: what
    /// `normalized` would leave as it is. (Two regions starting at the
    /// same place always collide.)
    fn is_normal(&self) -> bool {
        self.as_slice().windows(2).all(|w| w[0].start() < w[1].start() && !collide(w[0], w[1]))
    }

    /// The number of regions; at least 1.
    // No `is_empty`, as clippy asks: a set is never empty.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.as_slice().len()
    }

    /// Every region changed by `f`, then merged where they now
    /// collide; the primary stays primary (or the region it merged
    /// into). For changes that don't come from a patch: snapping to valid
    /// positions, moving cursors.
    #[inline]
    pub fn transform(&self, f: impl FnMut(Region) -> Region) -> Self {
        let mut new = self.clone();
        new.transform_in_place(f);
        new
    }

    /// `transform` on this selection itself: nothing is copied, and
    /// nothing allocated unless regions end up out of order or
    /// colliding.
    #[inline]
    pub(crate) fn transform_in_place(&mut self, mut f: impl FnMut(Region) -> Region) {
        // Changed in place, in one plain loop: `f` is the op's whole nest,
        // and called in two places, or in a loop the compiler splits, it
        // would inline into one only, the other paying a call per region
        // (+10-45% for 10 cursors and up). Merged only if needed: most
        // changes keep the order and collide nowhere.
        for region in self.as_mut_slice() {
            *region = f(*region);
        }
        if !self.is_normal() {
            let marked = self.iter().enumerate().map(|(i, s)| (*s, i == self.primary));
            *self = Self::normalized(marked.collect());
        }
    }

    /// The selection in the document after `patch`: every region mapped as
    /// `Region::map` does (text inserted at an edge stays outside, a
    /// cursor moves past text typed at it), then merged where they now
    /// collide, e.g. two cursors whose text in between was deleted.
    /// `None` if a region reaches past the document `patch` was made
    /// for.
    ///
    /// One walk over the patch for all starts and one for all ends
    /// (`Patch::map_positions`): O(regions + operations), not
    /// O(regions × operations) as mapping each region would be.
    /// The set is sorted without overlaps, so its starts are ascending,
    /// and so are its ends. A cursor is a single position and goes with
    /// the starts, which map `After`.
    pub fn map(&self, patch: &Patch) -> Option<Self> {
        let mut new = self.clone();
        new.map_in_place(patch)?;
        Some(new)
    }

    /// `map` on this selection itself, which is left as it was if it
    /// reaches past the document: nothing is copied, and nothing
    /// allocated unless regions collide after it.
    ///
    /// Regions are sorted and only touch, so the starts and ends in
    /// order (start, end, start, end, …) ascend, and one walk over the
    /// patch maps them all, each with its own `Assoc`. Where an end and
    /// the next start meet, the end (`Before`) comes first, as the walk
    /// needs.
    pub(crate) fn map_in_place(&mut self, patch: &Patch) -> Option<()> {
        // The last region ends furthest: if it fits, everything does.
        if self.as_slice().last().is_some_and(|last| last.end() > patch.len_before()) {
            return None;
        }
        if let Regions::One(region) = &mut self.regions {
            *region = map_one(*region, patch);
            return Some(());
        }
        let positions = self.as_mut_slice().iter_mut().flat_map(|region| {
            let (cursor, backward) = (region.is_cursor(), region.is_backward());
            region.goal = None; // mapped regions forget their column
            let Region { anchor, head, .. } = region;
            let (start, end) = if backward { (head, anchor) } else { (anchor, head) };
            // A cursor's two ends are one position, which goes `After`.
            let end_assoc = if cursor { Assoc::After } else { Assoc::Before };
            [(start, Assoc::After), (end, end_assoc)]
        });
        patch.map_sorted(positions);
        if !self.is_normal() {
            let marked = self.iter().enumerate().map(|(i, s)| (*s, i == self.primary));
            *self = Self::normalized(marked.collect());
        }
        Some(())
    }

    /// The set of `marked` regions (`true` marks the primary; exactly
    /// one is marked): sorted, then merged left to right.
    ///
    /// A region merges into the one before it (the result of earlier
    /// merges, so merges can chain) when they overlap, or when they touch
    /// and either is a cursor:
    ///
    /// ```text
    /// b.start < a.end                                 share a byte
    /// b.start == a.end and (a or b is a cursor)       a cursor at an edge,
    ///                                                 or two cursors together
    /// ```
    ///
    /// Two non-empty regions that only touch stay apart.
    fn normalized(mut marked: Vec<(Region, bool)>) -> Self {
        debug_assert_eq!(marked.iter().filter(|(_, p)| *p).count(), 1);
        // Stable, by start then end: a cursor comes before a region
        // starting at the same place.
        marked.sort_by_key(|(s, _)| (s.start(), s.end()));

        let mut merged: Vec<(Region, bool)> = Vec::with_capacity(marked.len());
        for (b, b_primary) in marked {
            match merged.last_mut() {
                Some((a, a_primary)) if collide(*a, b) => {
                    *a = merge(*a, b);
                    *a_primary |= b_primary;
                }
                _ => merged.push((b, b_primary)),
            }
        }
        if let [(region, _)] = merged[..] {
            return Self::single(region);
        }
        let primary = merged.iter().position(|(_, p)| *p).expect("one region is primary");
        Self {
            regions: Regions::Many(merged.into_iter().map(|(s, _)| s).collect()),
            primary,
        }
    }

    /// An empty set, which no other constructor makes: only a stand-in
    /// overwritten before anyone sees it, by the command engine or by
    /// history's open group. Allocates nothing, and counts for no bytes
    /// in history's size.
    pub(crate) fn placeholder() -> Self {
        Self { regions: Regions::Many(Vec::new()), primary: 0 }
    }
}

/// `for s in &set`, in document order, like `iter`.
impl<'a> IntoIterator for &'a Selection {
    type Item = &'a Region;
    type IntoIter = slice::Iter<'a, Region>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Default for Selection {
    /// A cursor at 0: the regions of a new document.
    fn default() -> Self {
        Self::single(Region::cursor(0))
    }
}


/// `old` mapped through `patch` on its own (it fits), as
/// `Selection::map_in_place` maps each region: two one-position walks,
/// cheaper for one region than the general walk over pairs.
fn map_one(old: Region, patch: &Patch) -> Region {
    let mut start = [old.start()];
    patch.map_positions(&mut start, Assoc::After).expect("it fits");
    if old.is_cursor() {
        return Region::cursor(start[0]);
    }
    let mut end = [old.end()];
    patch.map_positions(&mut end, Assoc::Before).expect("it fits");
    if old.is_backward() {
        Region::new(end[0], start[0])
    } else {
        Region::new(start[0], end[0])
    }
}

/// Must `b` merge into `a`? `a` starts no later than `b`.
fn collide(a: Region, b: Region) -> bool {
    b.start() < a.end() || (b.start() == a.end() && (a.is_cursor() || b.is_cursor()))
}

/// `a` and `b` (colliding, `a` starting no later) as one region. A
/// cursor disappears into the other region, which keeps its anchor
/// and head; two regions become their union, pointing the way `a`
/// points. Either way without a goal: the two may have aimed for
/// different columns.
fn merge(a: Region, b: Region) -> Region {
    let merged = if a.is_cursor() {
        b // a is at b's start (or both are the same cursor)
    } else if b.is_cursor() {
        a
    } else {
        let (start, end) = (a.start(), a.end().max(b.end()));
        if a.is_backward() {
            Region::new(end, start)
        } else {
            Region::new(start, end)
        }
    };
    Region { goal: None, ..merged }
}
