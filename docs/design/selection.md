# Selections

The `selection` layer (`src/selection.rs` and `src/selection/`).

Decisions: [8](../adr/0008-mapped-selections-keep-their-text.md) mapped selections keep their text, [10](../adr/0010-selections-will-belong-to-views.md) selections will belong to views.

## `Selection`

`Selection { anchor, head, goal }`, in byte offsets; a cursor is an
empty selection (`Selection::cursor`). `start`/`end` are the left and
right ends, whichever of anchor and head they are; `is_backward` when
the head is before the anchor.

**Mapping keeps the selected text** (`Selection::map`,
[ADR 8](../adr/0008-mapped-selections-keep-their-text.md)): text
inserted exactly at an edge stays outside, so the start maps `After`
and the end `Before`; a cursor maps `After` (it moves past typed
text). A selection changes only when its own text changes. Typing over
a selection needs no special case: the insert comes before the delete
in a canonical patch, so both ends land after the typed text and the
selection collapses to a cursor there. The ends never cross.

**The goal column** (`goal`, `with_goal`) is where vertical motion
aims: an intention, not a position. It lives on each selection, so it
travels with sorting and merging, and is part of `==`. Mapping and
merging forget it, and so does every motion but `Up`/`Down`. It counts
chars. Soft-wrapped (visual) movement is the view's job: it knows the
layout, and puts the result in with `Document::set_selections`.
Vertical motion itself is in the command layer
([commands](commands.md#where-the-head-goes-headings-and-rules)).

## `SelectionSet`

The selections of a document, sorted, never empty, with one primary.

- `new(primary, others)` and `single(selection)`: there is no empty
  set and no dangling primary index to make.
- **Merge rules:** cursors at the same place, overlapping selections
  (the union, in the direction of the left one), and a cursor inside or
  at the edge of a selection (it disappears) merge; two non-empty
  selections that only touch stay apart. A merged selection is primary
  if any of its parts was.
- `transform(f)` changes every selection and merges again (motions,
  snapping).
- `map(patch)` maps all selections through a patch in one sweep,
  O(K + E): one `map_positions` walk for all starts (`After`) and one
  for all ends (`Before`), then merged again. Tested against mapping
  each selection on its own.
- `iter`, `as_slice`, and `for s in &set`, in document order; `primary`
  and `primary_index`.

The edits at the selections (typing, deleting) are made by the edit
ops of the command layer ([commands](commands.md#edit-ops)).
