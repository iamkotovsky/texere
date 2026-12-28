# 12. The history limit counts bytes

Status: Accepted. Date: 2026-12-25.

## Context
Each undo step keeps its inverse, so history held every deleted text
for as long as the document was open.

## Decision
History sums `Transaction::size` (the content of its patches and
selections, `len` not `capacity`) and, after recording, drops the
oldest steps until the rest fit a limit (`DEFAULT_LIMIT`, 64 MiB;
`set_limit`). It never drops the newest step, so any change can be
undone, and never an undone step, because redo replays in order.

## Alternatives
- A step count (e.g. 1000): simpler, but one paste of a big file is a
  single step, so a count doesn't bound memory.
- `capacity` instead of `len`: closer to real memory, but depends on
  how each `Vec` grew, so the same edits could trim differently.

## Consequences
- Memory is bounded, predictably and testably.
- Dropping steps shifts history's indices; a saved point that was
  dropped is lost (`is_modified` stays true until the next save).
