# 19. Names for conditions and repetition

Status: Accepted. Date: 2026-12-28.
Settles the names ADR 15 left open. Amended by
[20](0020-times-on-every-op.md): `times` exists on motions too.

## Context
ADR 15 left five names open: `otherwise` and `fallback` for conditions,
and `by`, `repeat`, `times` for repetition. `repeat` and `times` look
like synonyms, and `by(3)` and `repeat(3)` give the same result on
`go(Right)`, so it seemed one of them could go.

## Decision
- **`a.when(g).otherwise(b)`**: `g` is checked *before* the op; `a`
  where it holds, `b` elsewhere. `otherwise` exists only after `when`.
- **`a.fallback(b)`**: checked *after*; where `a` left a selection
  unchanged, `b` runs.
- **`by(n)` is a rule**, next to `over`/`until`/`through`: step `n`
  units (chars, or lines for `Up`/`Down`). **A motion with no rules has
  an implicit `by(1)`**: that is what "`go(Right)` moves one char"
  means.
- **`m.repeat(n)`** repeats a motion, everything on its left, as one
  motion; rules may follow it (`over(word).repeat(3).over(blank)`).
- **`op.times(n)`** repeats an op, effects included.

Each name lives on one level, rule, motion or op, and the types keep
them apart: `repeat` doesn't exist on ops, `times` not on motions.

## Alternatives
- `else_`, `or_else`, `if_unchanged` for the conditions: a keyword with
  an underscore, too close to the dropped `or`, and awkward to read.
- Merging `by` into `repeat`: one name fewer, but `by` is also used as
  a rule in the middle of a chain (vim `e` is
  `go(Right).by(1).over(ws).over(word)`, which must step off the
  current char first), so the rule would need a new name anyway.

## Consequences
- `go(Right).by(3)` and `go(Right).repeat(3)` agree; harmless, two
  concepts that coincide in the simplest case.
- vim counts map directly: `3w` is `w.repeat(3)`, `d3w` is
  `w.repeat(3).select().then(delete())`, `3dw` is `dw.times(3)`.
