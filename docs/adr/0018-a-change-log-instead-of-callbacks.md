# 18. A change log instead of callbacks

Status: Proposed (the direction is set; the design is for later).
Date: 2026-12-28.

## Context
Views, syntax highlighting, LSP, other views' selections and search
results must learn about every text change, from every source: `run`,
`undo`, `redo`, later reloads and LSP edits.

## Decision
The document numbers its text versions and logs every patch it
applies, in its one funnel, so no source can be missed. Consumers keep
the last version they saw and pull: `changes_since(v)` returns one
composed patch, or `None` when `v` is too old and they must resync.
`run` returns an `Outcome` with only what the immediate caller needs
(e.g. whether the command had an effect); its fields are open.

## Alternatives
- A returned patch only: every caller must forward it, and one forgotten
  place silently desyncs a consumer.
- Callbacks: they run inside the document's `&mut` borrow (no reading or
  editing it from there), need `Rc<RefCell<…>>` in subscribers, and hide
  ordering.

## Consequences
- Patches compose, so a consumer catches up in one step (one batched
  LSP `didChange`).
- The log needs a bound; a consumer too far behind does a full resync.
- It's not the history: history merges, drops and trims steps.
- See [commands](../design/commands.md#later-and-where-it-plugs-in).
