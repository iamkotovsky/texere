# 14. Commands are descriptions, run in one pass

Status: Accepted (not implemented yet). Date: 2026-12-27.

## Context
With policy in the editor (ADR 13), editors need a way to write their
motions and operators that is easy (a few lines per motion) and still
fast with many cursors.

## Decision
A command is a description, built like an iterator chain and consumed
by `doc.run(cmd)`:

- **motions** (`go(Right).over(blank).until('\n')`): a start, rules in
  order, limits; an **action** says which end of the selection moves
  (`.extend()`, `.select()`, `.on(Start)`; moving by default);
- **ops**: one thing done to every selection, a selection op or an edit
  op (`insert`, `delete`); **modifiers** (`when`, `otherwise`,
  `fallback`, `times`); **`.then`** chains ops;
- the engine runs each op in one pass over the sorted selections; an
  edit op makes one `Patch`; one `run` is at most one undo step.

Builders are generic types, monomorphized like iterator adapters; a
hand-written closure is just another op. Motions read text through a
`Scanner` (a reading position, both directions, no allocation), not
the tree, so the engine controls seeking.

## Alternatives
- Closures over `(&PieceTree, Selection)` only: flexible, but every
  motion rewrites the same loops, and seeking can't be optimized later.
- An interpreted enum as the main form: easy to build at runtime, a
  `match` per step; kept for config files (ADR 17).

## Consequences
- The existing movement must be rebuilt on it within 10% of today's
  benchmark numbers; that's the check that the design is fast enough.
- See [API-SKETCH](../../API-SKETCH.md), sections 4–8 and 11.
