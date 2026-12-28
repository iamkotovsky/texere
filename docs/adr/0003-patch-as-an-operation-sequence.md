# 3. A patch is an operation sequence

Status: Accepted. Date: 2026-12-20.

## Context
Every layer needs to talk about one change: the text applies it, the
selections map through it, history inverts and composes it, and
later LSP and views consume it.

## Decision
`Patch` stores `Retain`/`Delete`/`Insert` ops covering the whole
document (as Helix and CodeMirror 6), with all inserted text in one
`String`. Input is a sorted edit list (`Edit { range, text }`) in the
old document's offsets. A canonical form (no empty ops, no same-kind
neighbours, `Insert` before an adjacent `Delete`) makes the
representation unique.

## Alternatives
- A plain edit list as storage: mapping and composing need a sweep that
  the op sequence already is.
- One `String` per insert: one allocation per cursor instead of one per
  patch.

## Consequences
- `apply`, `map_pos`, `invert`, `compose` are each one linear walk.
- Stored lengths catch a patch applied to the wrong document.
- Canonical form makes `==` work on representation, not on meaning;
  tests compare effects where that matters.
- See [change](../design/change.md).
