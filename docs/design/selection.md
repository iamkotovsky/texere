# Selections

The `selection` layer (`src/selection.rs` and `src/selection/`).

Decisions: [8](../adr/0008-mapped-selections-keep-their-text.md) mapped selections keep their text, [22](../adr/0022-caller-owned-selections.md) selections are owned by the caller, [23](../adr/0023-a-selection-is-a-set-of-regions.md) a selection is a set of regions.

**One kind of selection** ([ADR 23](../adr/0023-a-selection-is-a-set-of-regions.md)):
a selection's `Regions` are one or more `Region`s, one per cursor or
selected range. A single caret is a selection of one region, made cheap in the
data (kept inline), not by a second path through the engine: a second
kind of target made every command's speed depend on what else the
program ran. In prose, a selection's parts are *regions*; "a
selection" in the user's sense (text covered, as against a cursor) is
a region that isn't a cursor, which is what `is_selection` tests.

## `Region`

`Region { anchor, head, goal }`, in byte offsets; a cursor is an empty
region (`Region::cursor`). `start`/`end` are the left and right ends,
whichever of anchor and head they are; `is_backward` when the head is
before the anchor. A region is what is drawn, and what guards and
selection ops see (`SelectionOp::apply(text, region) -> Region`).

**Mapping keeps the selected text** (`Region::map`,
[ADR 8](../adr/0008-mapped-selections-keep-their-text.md)): text
inserted exactly at an edge stays outside, so the start maps `After`
and the end `Before`; a cursor maps `After` (it moves past typed
text). A region changes only when its own text changes. Typing over a
region needs no special case: the insert comes before the delete in a
canonical patch, so both ends land after the typed text and the
region collapses to a cursor there. The ends never cross.

**The goal column** (`goal`, `with_goal`) is where vertical motion
aims: an intention, not a position. It lives on each region, so it
travels with sorting and merging, and is part of `==`. Mapping and
merging forget it, and so does every motion but `Up`/`Down`. It counts
chars. Soft-wrapped (visual) movement is the view's job: it knows the
layout, and tracks the result as a new selection. Vertical motion
itself is in the command layer
([commands](commands.md#where-the-head-goes-headings-and-rules)).

## `Regions`

```rust
/// One or more regions, sorted, never overlapping, never empty; one is
/// primary.
pub struct Regions { regions: Storage, primary: usize }

enum Storage { One(Region), Many(Vec<Region>) }   // Many: two or more
```

- **Made whole:** `cursor(pos)` and `new(anchor, head)` for one
  region, as `Region::cursor` and `Region::new` make the region;
  `single(region)`; `from_regions(primary, others)` for many. There is
  no empty selection and no dangling primary index to make. `add`
  makes a region the new primary, merged with the rest (an
  alt+click).
- **Merge rules:** cursors at the same place, overlapping regions (the
  union, in the direction of the left one), and a cursor inside or at
  the edge of a region (it disappears) merge; two non-empty regions
  that only touch stay apart. A merged region is primary if any of its
  parts was. A result of one region is always `One`, so one selection
  is never stored two ways.
- **One region inline:** making, cloning (every history step holds two
  selections) and dropping a single caret never touch the heap.
- `iter`, `as_slice`, and `for r in &selection`, in document order;
  `primary` and `primary_index`; `len`, at least 1.

## Changed in place

Both ways a selection changes work on the regions where they are, and
merge only if they must: a quick pass checks that regions are still
sorted and collide nowhere, which nearly every change leaves true.

- `transform(f)` (crate-internal: `transform_in_place`) changes every
  region in one plain loop: motions, snapping. `f` is a selection op's
  whole nest, so it is called in exactly one place: called in two (a
  separate branch for one region), or in a loop the compiler splits,
  it inlined into one only, and 10 cursors and up ran 10–63% slower
  ([benchmarks](../benchmarks.md)).
- `map(patch)` (crate-internal: `map_in_place`) maps every region
  through a patch in one walk, O(regions + operations). Regions are
  sorted and only touch, so the starts and ends in order (start, end,
  start, end, …) ascend, and one walk (`Patch::map_sorted`) maps them
  all, each with its own `Assoc`: `After` for starts and cursors,
  `Before` for ends. Where an end and the next start meet, the end
  comes first, as the walk needs. One region takes two one-position
  walks, cheaper than the general one. Tested against mapping each
  region on its own.

The edits at the regions (typing, deleting) are made by the edit ops
of the command layer ([commands](commands.md#edit-ops)).
