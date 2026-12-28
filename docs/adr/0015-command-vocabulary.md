# 15. The command vocabulary

Status: Accepted (not implemented yet); its open names are settled by
[19](0019-conditions-and-repetition.md). Date: 2026-12-27.

## Context
The command API (ADR 14) needs names that read well, don't collide with
Rust keywords, and keep different ideas apart.

## Decision
- **Directions:** `Left`/`Right` (in text order, also in right-to-left
  text), `Up`/`Down`.
- **Rules:** `over(p)` (skip while `p` matches), `until(p)` (stop before
  a match), `through(p)` (stop after it).
- **Moving is the default action;** `.extend()`, `.select()`,
  `.on(side)` change it. (`.move()` is impossible: `move` is a keyword.)
- **A motion is already an op;** `.then` only chains ops.
- **Guards are checked before an op, fallbacks after:** CUA ← is
  `go(Left).when(is_cursor).otherwise(collapse(Start))`; smart Home is
  `go(LineStart).over(blank).fallback(go(LineStart))`.
- **A method applies to everything on its left,** as with iterators.

## Alternatives
- `Forward`/`Backward`: correct for right-to-left text, less familiar.
- `skip`/`to`/`past` for rules.
- A special `go(Left).or_collapse()` action, and `.or(b)` for fallbacks:
  easy to confuse with each other; `otherwise` and `fallback` name the
  different questions (before or after).

## Consequences
- Open names: `otherwise`, `fallback`, and `by` (units) / `repeat` (a
  motion's rules) / `times` (an op).
- See [commands](../design/commands.md#terms-and-grammar).
