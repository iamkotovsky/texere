# 7. The inverse is computed before applying

Status: Accepted. Date: 2026-12-24.

## Context
Undo needs the inverse of every change, and only the old text holds
the deleted bytes. `change` must not depend on `text`.

## Decision
`Transaction::new` computes `patch.invert(&text)` from the old text,
then the text applies the patch: two passes. Read access goes through
a small `TextSource` trait (`len`, `is_char_boundary`, `slice_into`)
implemented by `str`, `String`, `PieceTable` and `PieceTree`, so
`change` stays independent of `text`. `apply` stays unabstracted: each
structure has its own.

## Alternatives
- `apply` returning the inverse in one pass: faster in principle, but
  ties applying to history. Only if measurements ask for it.
- A piece-based inverse (deleted text is still in the append-only
  buffers, so an inverse could point at pieces instead of copying):
  deleting 100 MB would cost bytes, but `Patch` would know pieces.
  Open; decide after measuring.

## Consequences
- Clean layers: `change` works on strings in tests and on the tree in
  the document.
- Deleted text is copied into the inverse; history's size limit
  (ADR 12) bounds what that costs.
