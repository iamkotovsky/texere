# 9. Keep `Arc` nodes before snapshots exist

Status: Accepted. Date: 2026-12-25.

## Context
Tree nodes sit behind `Arc` with `make_mut`, meant for O(1) snapshots
(saving, highlighting or searching on another thread while the user
types). But snapshots aren't possible yet: the tree isn't `Clone`, and
its buffers aren't shared (a growing add buffer can move bytes a
snapshot points at). History keeps patches, so it doesn't need them.

## Decision
Keep `Arc` for now, and record what real snapshots need: buffers in
storage that never moves (e.g. append-only `Arc<str>` blocks), `Clone`
for the tree, `Send + Sync` checks, and a measurement of `Arc` vs
`Box`.

## Alternatives
- `Box` until snapshots are needed: free now, a refactor later.
- `Rc`: a plain counter, but single-threaded, which defeats the purpose.

## Consequences
- An estimated 0–5% per edit (one atomic check per tree level) and
  16 bytes per ~400-byte node, paid before the benefit exists.
- Snapshots become a contained change when the document needs a
  background reader.
- See [text](../design/text.md#snapshots-and-arc-later).
