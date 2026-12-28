# 21. `or_end`: the text's edge as part of a vertical move

Status: Accepted. Date: 2026-12-29.

## Context
CUA editors move ↑ on the first line to the start of the text (↓ on
the last to its end) and remember the column, so the way back lands
in it. `go(Up)` fails on the first line, and the key built as
`go(Up).fallback(go(TextStart))` reaches the edge with a jump, which
forgets the goal column like every motion but `Up`/`Down`. Worse, a
cursor that never moved vertically has no goal yet: only the first
vertical move computes it, from the column it starts in.

## Decision
`go(Up).or_end()` / `go(Down).or_end()`: where the line rules fail,
the motion goes to the edge of the text instead, as a vertical move,
so it keeps the goal, computing it first if there was none. Only a
total failure goes to the edge (`by(n)` still moves as far as it can).
It exists only on `Up` and `Down`, last in the motion; a const on
`LineRule` makes it free for motions without it. Plain `go(Up)` still
fails at the edge, as vim's `k` does.

## Alternatives
- A modifier that keeps selection state through an op,
  `go(TextStart).keep(Goal)`: general, but it can only keep a goal
  that exists, so a fresh cursor's first ↑ would still lose its
  column; making it compute one moves vertical logic into a generic
  modifier. Worth revisiting if selections gain a second kind of state.
- `fallback` keeping the old goal: wrong for sideways fallbacks (smart
  Home must forget it).
- `TextStart`/`TextEnd` keeping the goal: wrong for Ctrl+Home, after
  which ↓ goes to column 0.

## Consequences
- The CUA ↑ and ↓ keys are `go(Up).or_end()` and `go(Down).or_end()`
  (with `.extend()` for Shift).
- `.or_end()` for char rules (`until('x').or_end()`) is still to come.
- See [commands](../design/commands.md#where-the-head-goes-headings-and-rules).
