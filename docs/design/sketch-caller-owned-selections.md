# Sketch: caller-owned selections and the change log

**Status: a sketch, not built.** Decided in discussion on 2026-12-29/30,
recorded in [ADR 18](../adr/0018-a-change-log-instead-of-callbacks.md)
and [ADR 22](../adr/0022-caller-owned-selections.md); built in small
steps. When built, this folds into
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
4. **One mechanism for one selection and many.** `run` takes a single
   `Selection` or a `SelectionSet`; merging and one-pass speed come
   from using a set.
5. **Out of scope:** collaborative editing and identity anchors
   (CRDTs). Versions are what OT-style rebasing would build on.

## Document

```rust
pub struct Document { text: PieceTree, history: History, log: ChangeLog, id: DocId }

impl Document {
    fn new() -> Self;   fn from_str(text: &str) -> Self;
    fn text(&self) -> &PieceTree;
    fn history(&self) -> &History;   fn set_history_limit(&mut self, bytes: usize);
    fn mark_saved(&mut self);        fn is_modified(&self) -> bool;

    // versions and the change log
    fn version(&self) -> Version;
    fn set_change_log_limit(&mut self, bytes: usize);     // default 4 MiB
    fn changes_since(&self, v: Version) -> Result<impl Iterator<Item = &Patch>, RunError>;
    fn changes_since_composed(&self, v: Version) -> Result<Patch, RunError>;  // one batched patch, for the text

    // tracked values
    fn track<T: Trackable>(&self, value: T) -> Result<Tracked<T>, PositionError>;  // checked once
    fn current<'t, T: Trackable>(&self, t: &'t mut Tracked<T>) -> Result<&'t T, RunError>;

    // commands, undo and redo, on plain or tracked selections
    fn run(&mut self, target: &mut impl Target, command: impl Command) -> Result<Option<Patch>, RunError>;
    fn undo(&mut self, target: &mut impl Target) -> Result<Option<Patch>, RunError>;
    fn redo(&mut self, target: &mut impl Target) -> Result<Option<Patch>, RunError>;

    // positions from outside (clicks): snapped to valid ones, goals kept
    fn snap<T: Trackable>(&self, value: T) -> T;
}
```

Gone from today's `Document`: the `selections` field, `selections()`,
`set_selections` (assign your value; `snap` it if it came from
outside) and `add_cursor` (now `SelectionSet::add`, which makes the
new selection the primary).

## Versions and the change log

- `Version(u64)` counts **applied patches**: every `run` that changes
  the text, every `undo` (its inverse), every `redo` adds 1. A command
  that changes no text adds nothing. Undo moves the version *up*, so
  each number names one moment and the log stays linear.
- Each `run` is its own entry, even when history joins it into one
  undo step: the log records what was applied, history what undo
  means.

```rust
struct ChangeLog {
    patches: VecDeque<Patch>,   // patches[i]: version first + i → first + i + 1
    first: Version,             // the oldest version still caught up from
    size: usize,                // bytes kept, against the limit
}
// current version = first + patches.len(); version v is entry v - first
```

- Bounded by bytes, like history (ADR 12), with its own limit, 4 MiB
  by default; patches aren't shared with history. Past the limit the
  oldest patch goes and `first` moves up; version numbers are never
  reused, so a stamp can only fall off the front.
- `changes_since(v)`: `v < first` → `Err(TooOld)`, the consumer
  resyncs (a language server sends the whole text). `v == current` →
  nothing.

## Tracked values

```rust
pub struct Tracked<T> { value: T, version: Version, doc: DocId }   // fields private

pub trait Trackable: sealed::Sealed + Sized {                     // Selection, SelectionSet
    #[doc(hidden)] fn map(&self, patch: &Patch) -> Option<Self>;
}
```

- `doc.track(value)` checks the value once (in the text, on char
  boundaries) and stamps it with the document and its version: from
  then on it is valid by construction.
- A tracked value is read **only through the document**:
  `doc.current(&mut t)` catches it up first, so drawing never shows
  stale positions.
- **Catching up maps through each patch** since its version, not
  through one composed patch. Where a deletion touches a position the
  two can disagree (see To check), and patch by patch is the reference:
  what mapping on every edit would have done. It is also cheaper: a
  value is usually behind by one or two, and composing copies inserted
  text for nothing.
- `DocId(u64)`: unique per document (a global counter). A document
  copied or forked later (snapshots) gets a new id.

## What `run` accepts

```rust
pub trait Target: sealed::Sealed {
    #[doc(hidden)] fn prepare(&mut self, doc: &Document) -> Result<(), RunError>;
    #[doc(hidden)] fn targets(&mut self) -> Targets<'_>;
    #[doc(hidden)] fn finish(&mut self, doc: &Document);
}
// impl Target for Selection, SelectionSet, Tracked<Selection>, Tracked<SelectionSet>

#[doc(hidden)]
pub enum Targets<'a> { One(&'a mut Selection), Many(&'a mut SelectionSet) }
```

| target | `prepare` | `finish` |
|---|---|---|
| plain `Selection` / `SelectionSet` | check every selection: in the text, on char boundaries | nothing |
| `Tracked<…>` | check the document id; catch up through the log | stamp the current version |

- `Document::run` is generic over the target; `Command::run` stays
  non-generic (`Box<dyn Command>` keeps working). The engine sees
  `Targets` and `match`es once per op: `One` skips sorting, merging
  and allocating; `Many` is today's code.
- **Plain values** are current by the caller's promise: checked on
  every run, so an invalid one is an error, not a panic; a valid but
  stale one can't be detected. For one view, tests and tools.
- **Tracked values** are for anything that lives across edits made
  elsewhere (several views, plugins).

## Errors

```rust
/// Why `run`, `undo`, `redo`, `current` or `changes_since` couldn't use
/// a value. The value is left as it was, and nothing ran.
pub enum RunError {
    TooOld,                     // tracked: behind the oldest change in the log
    OtherDocument,              // tracked: another document's value
    NotInText(PositionError),   // plain: out of bounds or inside a char
}
```

For a tracked value that doesn't lag past the log, and a plain value
that is current, `run` never fails. Failing changes nothing (no
catch-up, no command, no step), so the caller can discard, replace or
snap the value.

## Undo and redo

- They replace the value with the step's selections (a set gets the
  whole set, a single `Selection` the step's primary) and stamp a
  tracked value with the new version. They need no catch-up, so they
  can't be `TooOld`; a tracked value from another document is
  `OtherDocument`.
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

// one view, plain values
let mut caret = Selection::cursor(0);
doc.run(&mut caret, go(Right))?;
doc.run(&mut caret, insert("x"))?;
doc.undo(&mut caret)?;

// multi-cursor: a set, merged, one pass per op
let mut cursors = SelectionSet::single(Selection::cursor(0));
cursors.add(Selection::cursor(6));
doc.run(&mut cursors, insert("> "))?;

// two views: tracked, each catches up by itself
let mut left = doc.track(SelectionSet::single(Selection::cursor(0)))?;
let mut right = doc.track(SelectionSet::single(Selection::cursor(8)))?;
doc.run(&mut left, insert("// "))?;          // right is now behind
let shown = doc.current(&mut right)?;        // caught up, for drawing
doc.run(&mut right, go(Down))?;

// a click: snap, then track
let clicked = doc.snap(Selection::cursor(click_offset));

// a language server, one batched change since it last synced
match doc.changes_since_composed(lsp.version) {
    Ok(patch) => lsp.did_change(&patch),
    Err(RunError::TooOld) => lsp.full_sync(doc.text()),
    Err(_) => unreachable!(),
}
lsp.version = doc.version();

// a key handler
match doc.run(&mut view.selections, command) {
    Ok(_) => {}
    Err(RunError::TooOld) => view.selections = doc.track(SelectionSet::default())?,
    Err(e) => log::error!("bug: {e:?}"),
}
```

## To check before building

- **A property test (done):** mapping through `a.compose(&b)` lands
  where mapping through `a` then `b` does, for positions no deletion
  touches (`map_pos` with both `Assoc`s, `Selection::map`). Inside
  deleted text or at its edges the path matters, and no mapping rule
  can fix it: composing merges a later insert into an earlier delete.
  So positions catch up patch by patch, and `changes_since_composed`
  is for consumers of the text.
- **A measurement:** what checking a plain value costs per run, at 1
  and 1000 selections. If it is too much for one cursor, plain values
  become a convenience for tests and tools only.

## Open, not decided

- Names: `Tracked`, `Trackable`, `Target`, `Targets`, `RunError`,
  `DocId`, `Version`, `current`, `snap`.
- What `run` returns besides the patch (ADR 18's open "outcome": e.g.
  whether the command had any effect).
- Other trackable values (anchors, diagnostics): `Trackable` is sealed
  to selections for now.

## Building it, in small steps

1. The ADRs: 18 accepted, 22 superseding 10 (done).
2. The property test (done: they agree away from deletions).
3. `Version`, `DocId` and the change log in `Document`, filled by
   `run`, `undo`, `redo`; `changes_since`; tests. Nothing else changes.
4. Measure checking plain values.
5. `Target` and `Targets`; `run`/`undo`/`redo` take a target; the
   engine on `Many` only. Tests and benches move to caller-owned
   selections; the `selections` field, `set_selections` and
   `add_cursor` go.
6. `Tracked`, `track`, `current`; tests with two views.
7. The `One` fast path, with the Backspace budget benchmark.
8. The docs: this sketch folds into the design docs.
