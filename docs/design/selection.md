# Selections

The `selection` layer (`src/selection.rs` and `src/selection/`).

Decisions: [8](../adr/0008-mapped-selections-keep-their-text.md) rule B.

- `Selection { anchor, head, goal }` in byte offsets (done); cursor =
  empty selection. `SelectionSet` (done) keeps them sorted, merges
  collisions, tracks a primary selection, is never empty. `transform(f)`
  changes every selection and merges again (snapping, movement).
  Typing builds its edits in the `insert` command, not here.
- Mapping keeps the selected text (done: `Selection::map`): text
  inserted exactly at an edge stays outside, so the start maps `After`,
  the end `Before`; a cursor maps `After` (moves past typed text). A
  selection only changes when its own text changes, so it never silently
  grows over text from undo, a formatter or a collaborator. Typing over
  a selection needs no special case: the insert comes before the delete
  in a canonical patch, so both ends land after the typed text and the
  selection collapses to a cursor there. The ends can never cross.
- `SelectionSet` merge rules (done): cursors at the same place, overlapping
  selections (union, direction of the left one), and a cursor inside or
  at the edge of a selection (it disappears) merge; two non-empty
  selections that only touch stay apart (two deliberate choices). A
  merged selection is primary if any part was. `new(primary, others)`
  makes an empty set or a dangling primary index impossible.
- Mapped through each `Patch` in a single sweep: O(K + E) (done:
  `SelectionSet::map`, one `map_positions` walk for all starts with
  `After` and one for all ends with `Before`, then merged again).
  Tested against mapping each selection on its own.
- Goal (sticky) column (done: `Selection::goal`, `with_goal`): on
  each selection, as Zed and Helix do, so it travels with merges and
  sorting. An intention, not a position: mapping, merging and building a
  selection anew forget it; part of `==`. Counted in chars for now; one
  measuring place, so display cells (tab width, `unicode-width`) can
  replace it. Soft-wrapped (visual) movement is the view's job: it knows
  the layout and puts the result in with `set_selections`.
  `move_up`/`move_down(extend)` done: first/last line → text start/end
  (goal kept), a plain move collapses a selection from its start/end;
  columns are measured only in `line_and_column` and `offset_at_column`.
