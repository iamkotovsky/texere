# 22. Selections are owned by the caller

Status: Accepted, amended by [23](0023-a-selection-is-a-set-of-regions.md)
(one kind of selection). Date: 2026-12-30.
Supersedes [10](0010-selections-will-belong-to-views.md).

## Context
ADR 10 kept one `SelectionSet` in `Document` and planned per-view sets
inside it for splits. But more than views hold selections: plugins, a
"find next" cursor, an LSP rename with no cursor at all. A document
that owns them needs a registry of them, ids and their lifetimes; and
an editor wants single cursors as well as sets.

## Decision
The document holds text, history and the change log
([ADR 18](0018-a-change-log-instead-of-callbacks.md)); selections
belong to the caller. `run`, `undo` and `redo` take them **tracked**:
a `Tracked<Selection>` or `Tracked<SelectionSet>`, stamped with the
`Version` it fits (which names its document), and checked once, by
`doc.track(value)`. Before a command a tracked value catches up
through the log, patch by patch; it is read only through the document
(`doc.current(&mut t)`), so drawing never shows stale positions.

What can't be used is an error, `RunError`: `TooOld` (behind the
log) or `OtherDocument` (another document's value). On an error the
value is left as it was and nothing runs; the caller discards,
replaces or snaps it (`doc.snap`).

Merging and one-pass speed come from using a set; the engine runs one
selection or a set, chosen once per op. Undo and redo are the
document's: they put the step's selections into whatever tracked
value they are given (a single `Selection` gets the step's primary).

## Alternatives
- A registry in the document (`doc.add_group(…)` → an id): nothing is
  ever stale, but it brings ids, a lifecycle, and the document still
  owns presentation state.
- Holder types (`Cursor`, `Group`) carrying the stamp: they only
  carried a version; `Tracked<T>` is one wrapper with a behaviour
  (catch up before use) for every kind of value.
- Mapping by the caller through the returned patch only: a forgotten
  holder silently goes stale (ADR 18).
- Snapping a value that is too old or invalid: it invents positions
  without telling anyone.
- Panicking on another document's value: a caller's bug, but a panic
  loses unsaved work (ADR 4); an error says the same and keeps the
  editor running.
- Cursors linked one by one: K independent runs cost K patches and
  K² mappings, and cursors at one place don't merge; a set does both.
- Plain `Selection` and `SelectionSet` values as well, current by the
  caller's promise: they would have to be checked on every run, and
  one char-boundary check per selection costs +9% to +43% of the
  cheapest motion (benchmarks, "Checking a plain selection value");
  unchecked, a stale one would panic inside the engine, and a valid
  but stale one could never be detected. A tracked value that is
  current costs one version compare.

## Consequences
- Several views, plugins and background buffers need nothing new
  from the document.
- `run` returns a `Result`; for values that don't lag past the log it
  never fails.
- Even one caret in one view is tracked; tests track theirs too.
- Two views typing in turns make separate undo steps (a join must
  start where the last step ended); undoing in one view a step made
  in another moves that view's selections to the step's.
- See [document](../design/document.md) (the sketch it began as is in git history).
