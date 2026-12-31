# Sketch: caller-owned selections and the change log

**Status: a sketch, mostly built.** Decided in discussion on
2026-12-29/31, recorded in
[ADR 18](../adr/0018-a-change-log-instead-of-callbacks.md),
[ADR 22](../adr/0022-caller-owned-selections.md) and
[ADR 23](../adr/0023-a-selection-is-a-set-of-regions.md). Built: the
change log, tracked values, and the document editing them (steps
3–6). Left: one kind of selection (ADR 23). When all of it is built,
this folds into [document](document.md), [selection](selection.md)
and [commands](commands.md), and the sketch goes.

Names below are ADR 23's: a **`Selection`** is one or more
**`Region`s** (today `SelectionSet` and `Selection`).

## The direction

1. **texere holds the document; the editor holds its views of it.**
   The document is text, history and a change log. Selections, like
   everything else that holds positions, belong to the caller.
2. **One way to stay in step: versions and a change log.** The
   document numbers every patch it applies; anything outside catches
   up by pulling the patches since the version it last saw.
3. **Stale is normal, not an error:** a value behind catches up by
   itself. Only what can't be caught up is an error, and the caller
   decides what to do (discard, snap, resync); nothing is snapped
   silently.
4. **One kind of selection, one engine path.** A selection has one or
   more regions; one caret is a selection of one region, made cheap in
   the data, not by a second path. A command's speed doesn't depend on
   what else the program runs.
5. **Out of scope:** collaborative editing and identity anchors
   (CRDTs). Versions are what OT-style rebasing would build on.

## Document

```rust
pub struct Document { text: PieceTree, history: History, log: ChangeLog }

impl Document {
    fn new() -> Self;   fn from_str(text: &str) -> Self;
    fn text(&self) -> &PieceTree;
    fn history(&self) -> &History;   fn set_history_limit(&mut self, bytes: usize);
    fn mark_saved(&mut self);        fn is_modified(&self) -> bool;

    // versions and the change log (built)
    fn version(&self) -> Version;
    fn set_change_log_limit(&mut self, bytes: usize);     // default 4 MiB
    fn changes_since(&self, v: Version) -> Result<impl ExactSizeIterator<Item = &Patch>, LogError>;
    fn changes_since_composed(&self, v: Version) -> Result<Patch, LogError>;  // for the text
    fn last_patch(&self) -> Option<&Patch>;

    // tracked selections (built, generic over the kind until ADR 23)
    fn snap(&self, selection: Selection) -> Selection;    // positions from outside
    fn track(&self, selection: Selection) -> Result<Tracked, PositionError>;  // checked once
    fn current<'t>(&self, t: &'t mut Tracked) -> Result<&'t Selection, LogError>;

    // commands, undo and redo (built, generic over the kind until ADR 23)
    fn run(&mut self, t: &mut Tracked, command: impl Command) -> Result<bool, LogError>;
    fn undo(&mut self, t: &mut Tracked) -> Result<bool, LogError>;
    fn redo(&mut self, t: &mut Tracked) -> Result<bool, LogError>;
}
```

- `run` returns whether the text changed; the patch is `last_patch`,
  borrowed from `&self`, so it can be held while reading the text (a
  patch borrowed from `run`'s `&mut self` kept the document locked).
- Gone (step 6): the `selections` field, `selections()`,
  `set_selections` (track a selection; `snap` it first if it came from
  outside) and `add_cursor` (`add` on the selection, which makes the
  new region the primary).

## Selection and Region (ADR 23, to build)

```rust
/// One or more regions, sorted, never overlapping, never empty; one is
/// primary. One region is kept inline: no heap for one caret.
pub struct Selection { regions: Regions, primary: usize }

impl Selection {
    fn cursor(pos: usize) -> Self;                 // one region
    fn new(anchor: usize, head: usize) -> Self;    // one region
    fn from_regions(primary: Region, others: impl IntoIterator<Item = Region>) -> Self;
    fn add(&mut self, region: Region);             // the new primary, merged
    fn primary(&self) -> Region;
    fn iter(&self) -> impl Iterator<Item = &Region>;   fn len(&self) -> usize;
    fn map(&self, patch: &Patch) -> Option<Self>;
}

/// One range of a selection: what is drawn, what guards and ops see.
pub struct Region { pub anchor: usize, pub head: usize, pub goal: Option<usize> }
// cursor(), new(), start(), end(), range(), is_cursor(), is_backward(), map()
```

- `SelectionOp::apply(&self, text, region: Region) -> Region`; guards
  take `&Region`; history's steps store `Selection`s.
- The engine applies an op to the regions **in place**, one call of
  the op in one loop, then merges only where regions now collide (a
  linear check, non-generic code). The selection a command started
  with, for undo, is copied on its first op: one region inline is a
  plain copy.

## Versions and the change log

- A `Version` names a document (its `DocId`, from a global counter)
  and counts the **patches it applied**: every `run` that changes the
  text, every `undo` (its inverse), every `redo` adds 1. A command that
  changes no text adds nothing. Undo moves the version *on*, so each
  version names one moment and the log stays linear. A document copied
  or forked later (snapshots) gets a new id.
- Each `run` is its own entry, even when history joins it into one
  undo step: the log records what was applied, history what undo
  means.

```rust
struct ChangeLog {                // src/document/log.rs
    doc: DocId,
    patches: VecDeque<Patch>,     // patches[i]: version first + i → first + i + 1
    first: u64,                   // the oldest version still caught up from
    size: usize, limit: usize,    // bytes kept, against the limit
}
// current version = first + patches.len(); version v is entry v - first
```

- Bounded by bytes, like history (ADR 12), with its own limit, 4 MiB
  by default; patches aren't shared with history. Past the limit the
  oldest patch goes and `first` moves up, but the newest is always
  kept, so one behind can always catch up. Version numbers are never
  reused, so a stamp can only fall off the front.
- `changes_since(v)`: `Err(LogError::TooOld)` if `v` is older than the
  log (the consumer resyncs: a language server sends the whole text),
  `Err(LogError::OtherDocument)` for another document's version;
  nothing if `v` is current.

## Tracked selections (built)

```rust
pub struct Tracked { selection: Selection, version: Version }   // fields private
```

- `doc.track(selection)` checks it once (in the text, on char
  boundaries) and stamps it with the current version: from then on it
  is valid by construction.
- A tracked selection is read **only through the document**:
  `doc.current(&mut t)` catches it up first, so drawing never shows
  stale positions. Current already, that is one comparison.
- **Catching up maps through each patch** since its version, not
  through one composed patch. Where a deletion touches a position the
  two can disagree, and patch by patch is the reference: what mapping
  on every edit would have done. It is also cheaper: a selection is
  usually behind by one or two, and composing copies inserted text.
- There are **no plain values**: checking an untrusted selection before
  every run costs +9% to +43% of the cheapest motion; a tracked one
  that is current costs one version compare.

## Errors (built)

`LogError`, for `changes_since`, `current`, `run`, `undo` and `redo`:

```rust
pub enum LogError {
    TooOld,          // behind the oldest change in the log
    OtherDocument,   // another document's version or selection
}
```

For a selection that doesn't lag past the log, `run` never fails.
Failing changes nothing (no catch-up, no command, no step), so the
caller can discard, replace or snap it.

## Undo and redo (built)

- They replace the selection with the step's and stamp it with the
  new version. They need no catch-up, so they can't be `TooOld`; a
  selection from another document is `OtherDocument`.
- Undo is the document's, not a view's: undoing in one view a step
  made in another puts that view's selection where the step's was.
- Joins follow from the selections: a step joins only if it starts
  where the last one ended, so two views typing in turns make separate
  steps.

## Using it

```rust
let mut doc = Document::from_str("hello\nworld");

// one view, one caret
let mut caret = doc.track(Selection::cursor(0))?;
doc.run(&mut caret, go(Right))?;
if doc.run(&mut caret, insert("x"))? {
    lsp.did_change(doc.last_patch().unwrap(), doc.text());
}
doc.undo(&mut caret)?;

// multi-cursor: more regions, merged, one pass per op
let mut cursors = Selection::cursor(0);
cursors.add(Region::cursor(6));
let mut cursors = doc.track(cursors)?;
doc.run(&mut cursors, insert("> "))?;

// two views: each catches up by itself
let mut left = doc.track(Selection::cursor(0))?;
let mut right = doc.track(Selection::cursor(8))?;
doc.run(&mut left, insert("// "))?;          // right is now behind
let shown = doc.current(&mut right)?;        // caught up, for drawing
doc.run(&mut right, go(Down))?;

// a click: snap, then track
let clicked = doc.track(doc.snap(Selection::cursor(click_offset)))?;

// a language server, one batched change since it last synced
match doc.changes_since_composed(lsp.version) {
    Ok(patch) => lsp.did_change(&patch),
    Err(LogError::TooOld) => lsp.full_sync(doc.text()),
    Err(LogError::OtherDocument) => unreachable!("one document per server"),
}
lsp.version = doc.version();
```

## Checked before building

- **A property test (done):** mapping through `a.compose(&b)` lands
  where mapping through `a` then `b` does, for positions no deletion
  touches. Inside deleted text or at its edges the path matters, so
  positions catch up patch by patch, and `changes_since_composed` is
  for consumers of the text.
- **A measurement (done):** checking a plain value per run is over
  budget, so there are no plain values.
- **A measurement (done):** a second engine path for one range made
  the same commands on sets 50–60% slower in a program using both; so
  one kind of selection (ADR 23). `benches/mixed.rs` measures every
  command in such a program.

## Open, not decided

- ADR 18's open "outcome": more than whether the text changed (e.g.
  whether the selection moved).
- Names: `Tracked`, `current`, `snap`, `last_patch`.
- Other tracked values (anchors, diagnostics): only selections for now.

## Building it, in small steps

1. The ADRs: 18 accepted, 22 superseding 10 (done).
2. The property test (done: they agree away from deletions).
3. Versions and the change log in `Document` (done).
4. Measure checking plain values (done: too dear, no plain values).
5. `Tracked`, `track` and `current`, next to the old API (done).
6. `run`/`undo`/`redo` take a tracked value; the old selection API
   goes (done).
7. A second engine path for one `Selection` (tried, not kept: see
   ADR 23).
8. `benches/mixed.rs`: each command alone and in a mixed program
   (done).
9. The rename: `SelectionSet` → `Selection`, `Selection` → `Region`.
   Nothing else changes (done).
10. `Tracked` concrete, `Trackable` gone: one engine path (done; the
    loops then became a boundary, see benchmarks, "The loop as a
    boundary").
11. One region kept inline in a `Selection`; measured (done, with
    `transform` changing regions in place and merging only on
    collision).
12. The rest in place: `map` without its vectors, and the engine
    without cloning the selection it keeps as `before`; the two
    benchmark binaries agree within noise (done: within 3% or 2 ns a
    command, see benchmarks, "Everything in place").
13. The docs: this sketch folds into the design docs.
