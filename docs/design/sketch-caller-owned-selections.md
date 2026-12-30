# Sketch: caller-owned selections and the change log

**Status: a sketch, partly built.** Decided in discussion on
2026-12-29/30, recorded in
[ADR 18](../adr/0018-a-change-log-instead-of-callbacks.md) and
[ADR 22](../adr/0022-caller-owned-selections.md). Built so far: the
change log (step 3). When all of it is built, this folds into
[document](document.md), [selection](selection.md) and
[commands](commands.md), and the sketch goes.

## The direction

1. **texere holds the document; the editor holds its views of it.**
   The document is text, history and a change log. Selections, like
   everything else that holds positions, belong to the caller.
2. **One way to stay in step: versions and a change log.** The
   document numbers every patch it applies; anything outside catches
   up by pulling the patches since the version it last saw. The patch
   `run` returns is a convenience, never the only path.
3. **Stale is normal, not an error:** a value behind catches up by
   itself. Only what can't be caught up is an error, and the caller
   decides what to do (discard, snap, resync); nothing is snapped
   silently.
4. **One mechanism for one selection and many.** `run` takes a
   tracked `Selection` or `SelectionSet`; merging and one-pass speed
   come from using a set.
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

    // tracked values
    fn track<T: Trackable>(&self, value: T) -> Result<Tracked<T>, PositionError>;  // checked once
    fn current<'t, T: Trackable>(&self, t: &'t mut Tracked<T>) -> Result<&'t T, RunError>;

    // commands, undo and redo, on tracked selections
    fn run(&mut self, t: &mut Tracked<impl Trackable>, command: impl Command) -> Result<Option<&Patch>, RunError>;
    fn undo(&mut self, t: &mut Tracked<impl Trackable>) -> Result<Option<&Patch>, RunError>;
    fn redo(&mut self, t: &mut Tracked<impl Trackable>) -> Result<Option<&Patch>, RunError>;

    // positions from outside (clicks): snapped to valid ones, goals kept
    fn snap<T: Trackable>(&self, value: T) -> T;
}
```

Gone from today's `Document`: the `selections` field, `selections()`,
`set_selections` (track your value; `snap` it first if it came from
outside) and `add_cursor` (now `SelectionSet::add`, which makes the
new selection the primary).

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
- `run`, `undo` and `redo` return the patch **borrowed from the log**:
  the log needs its own copy, and cloning a second one for the caller
  cost a single cursor 50 ns per edit.

## Tracked values

```rust
pub struct Tracked<T> { value: T, version: Version }   // fields private

pub trait Trackable: sealed::Sealed + Sized {          // Selection, SelectionSet
    #[doc(hidden)] fn map(&self, patch: &Patch) -> Option<Self>;
    #[doc(hidden)] fn targets(&mut self) -> Targets<'_>;           // for the engine
    #[doc(hidden)] fn restore(&mut self, step: &SelectionSet);     // for undo and redo
}

#[doc(hidden)]
pub enum Targets<'a> { One(&'a mut Selection), Many(&'a mut SelectionSet) }
```

- `doc.track(value)` checks the value once (in the text, on char
  boundaries) and stamps it with the current version: from then on it
  is valid by construction.
- A tracked value is read **only through the document**:
  `doc.current(&mut t)` catches it up first, so drawing never shows
  stale positions.
- **Catching up maps through each patch** since its version, not
  through one composed patch. Where a deletion touches a position the
  two can disagree, and patch by patch is the reference: what mapping
  on every edit would have done. It is also cheaper: a value is usually
  behind by one or two, and composing copies inserted text for nothing.
- There are **no plain values**: checking an untrusted `Selection` or
  `SelectionSet` before every run costs +9% to +43% of the cheapest
  motion (one char-boundary check per selection, see "Checking a plain
  selection value" in the benchmarks), while a tracked value that is
  current costs one version compare. Even one caret is tracked.

## The engine

- `Document::run` is generic over the tracked type; `Command::run`
  stays non-generic (`Box<dyn Command>` keeps working). The engine
  sees `Targets` and `match`es once per op: `One` skips sorting,
  merging and allocating; `Many` is today's code.
- `run`: check the document, catch up, run the command on the value,
  stamp it with the version after.

## Errors

```rust
/// Why `run`, `undo`, `redo` or `current` couldn't use a tracked value.
/// The value is left as it was, and nothing ran.
pub enum RunError {
    TooOld,          // behind the oldest change in the log
    OtherDocument,   // another document's value
}
```

The same two cases as `LogError`, which `changes_since` returns:
whether they become one type is open. For a value that doesn't lag
past the log, `run` never fails. Failing changes nothing (no catch-up,
no command, no step), so the caller can discard, replace or snap the
value.

## Undo and redo

- They replace the value with the step's selections (a set gets the
  whole set, a single `Selection` the step's primary) and stamp it
  with the new version. They need no catch-up, so they can't be
  `TooOld`; a value from another document is `OtherDocument`.
- Undo is the document's, not a view's: undoing in one view a step
  made in another puts that view's selections where the step's were.
- A step made from a single `Selection` stores a set of one; history
  doesn't change.
- Joins follow from the selections: a step joins only if it starts
  where the last one ended, so two views typing in turns make separate
  steps.

## Using it

```rust
let mut doc = Document::from_str("hello\nworld");

// one view, one caret
let mut caret = doc.track(Selection::cursor(0))?;
doc.run(&mut caret, go(Right))?;
doc.run(&mut caret, insert("x"))?;
doc.undo(&mut caret)?;

// multi-cursor: a set, merged, one pass per op
let mut set = SelectionSet::single(Selection::cursor(0));
set.add(Selection::cursor(6));
let mut cursors = doc.track(set)?;
doc.run(&mut cursors, insert("> "))?;

// two views: each catches up by itself
let mut left = doc.track(SelectionSet::single(Selection::cursor(0)))?;
let mut right = doc.track(SelectionSet::single(Selection::cursor(8)))?;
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

// a key handler
match doc.run(&mut view.selections, command) {
    Ok(_) => {}
    Err(RunError::TooOld) => view.selections = doc.track(SelectionSet::default())?,
    Err(e) => log::error!("bug: {e:?}"),
}
```

## Checked before building

- **A property test (done):** mapping through `a.compose(&b)` lands
  where mapping through `a` then `b` does, for positions no deletion
  touches (`map_pos` with both `Assoc`s, `Selection::map`). Inside
  deleted text or at its edges the path matters, and no mapping rule
  can fix it: composing merges a later insert into an earlier delete.
  So positions catch up patch by patch, and `changes_since_composed`
  is for consumers of the text.
- **A measurement (done):** checking a plain value per run is over
  budget, so there are no plain values.

## Open, not decided

- What `run` returns. A patch borrowed from `&mut self` keeps the
  document borrowed: a caller can't read `doc.text()` while holding it
  (a language server needs both). Alternatives: return something small
  and `Copy` (the new `Version`, or whether the text changed) and read
  the patch through `&self` (`changes_since`, a `last_change`).
  Also ADR 18's open "outcome": e.g. whether the command had any
  effect. To settle in step 5.
- Whether `RunError` and `LogError` are one type.
- Names: `Tracked`, `Trackable`, `Targets`, `RunError`, `current`,
  `snap`.
- Other trackable values (anchors, diagnostics): `Trackable` is sealed
  to selections for now.

## Building it, in small steps

1. The ADRs: 18 accepted, 22 superseding 10 (done).
2. The property test (done: they agree away from deletions).
3. Versions and the change log in `Document`, filled by `run`, `undo`,
   `redo`; `changes_since`; tests (done).
4. Measure checking plain values (done: too dear, no plain values).
5. `Tracked`, `Trackable`, `track` and `current`, next to today's API:
   a value catches up through the log; tests with two values.
6. `run`/`undo`/`redo` take a tracked value, the engine on `Many`
   only; tests and benches move to tracked selections; the
   `selections` field, `set_selections` and `add_cursor` go, `snap`
   and `SelectionSet::add` come.
7. The `One` fast path, with the Backspace budget benchmark.
8. The docs: this sketch folds into the design docs.
