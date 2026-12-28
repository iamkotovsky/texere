# 5. Lanes for multi-cursor typing

Status: Accepted. Date: 2026-12-20 (implemented 2026-12-22).

## Context
With one shared add buffer, N cursors' typed text interleaves
(`a₁ a₂ a₃ b₁ b₂ b₃ …`), no piece can be extended, and every keystroke
adds N pieces: 100 cursors × 100 keys ≈ 10 000 pieces.

## Decision
`apply` sends the k-th insert of a `Patch` to add buffer k ("lane k"),
created on demand. Multi-cursor typing makes the same inserts in the
same order every keystroke, so each cursor's text stays contiguous in
its own buffer, and its piece can be extended. The text layer knows
nothing about cursors.

## Alternatives
- Compaction from the composed undo group: re-append each cursor's text
  when a group closes. Kept in mind, not needed.
- Accept the fragmentation: reading and memory get worse with every
  keystroke.

## Consequences
- 2N+1 pieces for any number of keystrokes.
- Adding or removing a cursor shifts lanes and costs one keystroke's
  worth of extra pieces.
- Buffers = 1 + the most inserts in one patch.
- See [text](../design/text.md#multi-cursor-fragmentation-solved-lanes).
