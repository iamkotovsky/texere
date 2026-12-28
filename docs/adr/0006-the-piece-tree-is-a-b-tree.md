# 6. The piece tree is a B-tree

Status: Accepted. Date: 2026-12-23.

## Context
The piece table (`Vec<Piece>`) finds offsets and lines in O(pieces):
190 ms for 100 line lookups at 200 000 pieces. A tree of pieces with
summaries makes them O(log n). The first plan was VS Code's red-black
tree.

## Decision
A B-tree of pieces: nodes hold up to 16 entries inline (`ArrayVec`; 4
under `cfg(test)`, so small test documents make deep trees), at least
half full except the root. Each child carries `Metrics { bytes,
line_breaks }` of its subtree; offset and line lookups are one descent.

## Alternatives
- A red-black tree (VS Code): one piece per node, a pointer chase per
  level; worse for the cache.
- A rope with text in the leaves (ropey, crop): no fragmentation, but
  multi-cursor typing and lanes (ADR 5) are the reason for pieces.

## Consequences
- 100 line lookups at 200 000 pieces: 17.6 µs instead of 190 ms.
- About 2× crop on edits: crop's leaves are 2 KB gap buffers in a
  shallower tree ("open performance work" in the benchmarks).
- The piece table stays as a test model and benchmark baseline.
- See [text](../design/text.md#piece-tree-done-srctexttree).
