# 23. A selection is a set of regions

Status: Accepted. Date: 2026-12-31.
Amends [22](0022-caller-owned-selections.md): what `run` takes.

## Context
ADR 22 let `run`, `undo` and `redo` take a tracked `Selection` (one
range) or a tracked `SelectionSet`, so `Document::run` was generic over
the target, and a path of its own for one `Selection` was planned. Built
as a second branch in the engine, that path made one caret 13–41%
faster, but the same commands on sets ran 50–60% slower in a program
that used both (benchmarks, "The same commands in a mixed program").
The engine is fast because each command's op nest inlines into the
per-selection loop, and a function with one caller inlines more readily
than one with two: two kinds of target gave every op two callers. Even
without the second path, compiling `run` for both types costs the
cheapest motions 5–7%. Speed must not depend on what else the program
runs.

## Decision
One kind of selection. `Selection` is what the user sees: one or more
**regions**, sorted, never overlapping, never empty, one of them
primary (today's `SelectionSet`). `Region` is one range of it: anchor,
head and goal column (today's `Selection`). Regions are public, for
drawing them, for guards and for selection ops, which work on one
region at a time; but only a `Selection` is tracked and edited.

- `Tracked` is concrete (no type parameter); `Trackable` goes.
  `Document::run` is generic only over the command, so each command
  compiles to one engine path, whoever calls it.
- One caret is a selection of one region. It is made cheap in the data,
  not the engine: a `Selection` keeps one region inline, with no heap
  allocation, and the engine applies an op to the regions in place,
  merging only where they now collide.

## Alternatives
- Two engine paths, one for a single range, one for a set: the result
  above; and every new caller (plugins, keymaps) can move the speed.
- `#[inline(always)]` on every op: it brought back some commands and
  not others; each attribute fixes one inlining decision, and the next
  caller breaks another.
- The single range private: editors draw each region, and guards and
  ops look at one; it has to be a public type.
- Keeping the names `Selection` and `SelectionSet`: "selection" would
  name the part and not what the user selected, and one caret would
  read as a special case.

## Consequences
- Every command's speed is measured twice, alone (`benches/document.rs`)
  and in a program that runs it in other ways too (`benches/mixed.rs`):
  the two must agree within noise.
- A rename through the crate and its docs: `SelectionSet` → `Selection`,
  `Selection` → `Region`, `selections` → `regions` where it means the
  parts.
- `SelectionOp::apply` and guards take a `Region`; history stores
  `Selection`s.
- See [selection](../design/selection.md) and [document](../design/document.md) (the sketch it began as is in git history).

## Addendum (2026-12-31): the loop as a boundary
One kind of selection was not enough: a command run through
`&dyn Command` anywhere in a program still slowed its static path by
5–7%, and which other commands a program held moved another by 11%.
Every op's loop (`run_each`, `edit_each`) is now `#[inline(never)]`:
one compiled function per op, the same for every caller, into which
the op inlines. Speed is then the code's, not the program's: each
command costs the same alone, in a mixed program and through `dyn`,
within ±3%, for one call per op (benchmarks, "The loop as a boundary").

## Addendum (2027-01-01): the rule in nanoseconds too
With regions changed in place (steps 11–12) a motion costs 14 ns, and
3% of it is less than the one indirect call a `dyn` command costs. The
rule is now: within 3%, or within 2 ns per command, whichever is larger
(benchmarks, "Everything in place").
