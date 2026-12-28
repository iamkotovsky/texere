# 20. `times` on every op

Status: Accepted. Date: 2026-12-28.
Amends [19](0019-conditions-and-repetition.md): its line "`times` not
on motions".

## Context
ADR 19 kept each repetition name on one level: `repeat` on motions,
`times` on ops, and neither on the other, so that `go(Right).repeat(3)`
and `go(Right).times(3)` wouldn't be two spellings of one thing. But a
motion with an action is a complete op, and there the two differ:
`go(Right).repeat(3).select()` selects three chars (one motion over
them, then the action), `go(Right).select().times(3)` selects the third
(the whole op three times, each `select` starting at the head).

## Decision
`times(n)` exists on every selection op, motions included: it is a
provided method of `SelectionOp`, like `when` and `fallback`. `repeat`
stays on motions only, and only on headings that step (`Left`,
`Right`, `Up`, `Down`).

## Alternatives
- Keep `times` off motions: a separate trait for "ops that are not
  motions", only to exclude one method, and the `[abc]`/`ab[c]`
  difference above couldn't be written.

## Consequences
- On a bare motion `go(Right).times(3)` and `go(Right).repeat(3)`
  agree, as `by(3)` and `repeat(3)` already do (ADR 19); harmless.
- The rule of thumb is unchanged: `repeat` for a count inside a motion
  (vim `3w`), `times` for repeating an op with its effects (vim `3dd`).
