# 18. A change log instead of callbacks

Status: Accepted. Date: 2026-12-28 (proposed), 2026-12-30 (designed
and accepted).

## Context
Views, syntax highlighting, LSP, other views' selections and search
results must learn about every text change, from every source: `run`,
`undo`, `redo`, later reloads and LSP edits. With selections owned by
the caller ([ADR 22](0022-caller-owned-selections.md)), the document
no longer maps any of them itself: everything that holds positions is
such a consumer.

## Decision
The document numbers its text versions and logs every patch it
applies, in its one funnel, so no source can be missed. Consumers keep
the last version they saw and pull.

- **A version counts applied patches** (`Version(u64)`): every `run`
  that changes the text, every `undo` (its inverse) and `redo` adds 1;
  a command that changes no text adds nothing. Undo moves the version
  up, so each number names one moment and the log stays linear. Each
  `run` is its own entry, even when history joins it into one step.
- **The log** is a queue of patches and the version it starts at:
  version `v` is entry `v - first`, found in O(1). It is bounded by
  bytes, with its own limit (`set_change_log_limit`, 4 MiB by
  default); past it the oldest patch goes and `first` moves up.
  Version numbers are never reused.
- **`changes_since(v)`** gives the patches since `v`, one by one;
  `changes_since_composed(v)` gives them as one patch (one batched LSP
  `didChange`), for consumers of the text only. A `v` older than the
  log is `Err(TooOld)`: the consumer resyncs.
- **`run` returns the patch** it applied, as `undo` and `redo` do: a
  convenience for the immediate caller, never the only way to learn
  of a change. What else it returns is open.

## Alternatives
- A returned patch only: every caller must forward it, and one forgotten
  place silently desyncs a consumer.
- Callbacks: they run inside the document's `&mut` borrow (no reading or
  editing it from there), need `Rc<RefCell<…>>` in subscribers, and hide
  ordering.
- Undo moving the version back: two histories could reach the same
  number with different texts, and a stamp would be ambiguous.
- Sharing patches with history (`Arc<Patch>`): history composes joined
  changes into new patches, so it would save little, and it puts an
  `Arc` on history's path.
- A bound by count: one paste can be megabytes (as for history, ADR 12).
- Snapping a consumer that is too old: it would invent positions
  silently; an error lets the caller choose.

## Consequences
- A consumer catches up in one step, or knows it must resync.
- The log duplicates up to its limit of patches history also keeps.
- It's not the history: history merges, drops and trims steps.
- Mapping positions through one composed patch agrees with mapping
  them patch by patch only where no deletion touches them: composing
  merges a later insert into an earlier delete, and canonical form
  puts the insert first (ADR 3). So anything holding positions catches
  up patch by patch, and the composed patch is for the text, which is
  the same either way. Property tests pin both.
- See [document](../design/document.md#versions-and-the-change-log) (the sketch it began as is in git history).
