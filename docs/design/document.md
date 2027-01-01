# Document

The `document` layer (`src/document.rs` and `src/document/`): the
text, its history and a change log. It has no editing commands of its
own: everything that moves a selection or changes the text is a
command, run with `Document::run` (see [commands](commands.md)).

Decisions: [4](../adr/0004-result-for-stale-input-panic-for-bugs.md) errors, [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md)–[20](../adr/0020-times-on-every-op.md) the command API, [18](../adr/0018-a-change-log-instead-of-callbacks.md) the change log, [22](../adr/0022-caller-owned-selections.md) caller-owned selections, [23](../adr/0023-a-selection-is-a-set-of-regions.md) one kind of selection.

## The direction

1. **texere holds the document; the editor holds its views of it.**
   The document is text, history and a change log. Selections, like
   everything else that holds positions, belong to the caller: a
   view, a plugin, a "find next" cursor each track their own.
2. **One way to stay in step: versions and a change log.** The
   document numbers every patch it applies; anything outside catches
   up by pulling the patches since the version it last saw. There are
   no callbacks.
3. **Stale is normal, not an error:** a selection behind catches up by
   itself. Only what can't be caught up is an error, and the caller
   decides what to do (discard, snap, resync); nothing is snapped
   silently.
4. **Out of scope:** collaborative editing and identity anchors
   (CRDTs). Versions are what OT-style rebasing would build on.

```rust
pub struct Document { text: PieceTree, history: History, log: ChangeLog }

impl Document {
    fn new() -> Self;   fn from_str(text: &str) -> Self;
    fn text(&self) -> &PieceTree;
    fn history(&self) -> &History;   fn set_history_limit(&mut self, bytes: usize);
    fn mark_saved(&mut self);        fn is_modified(&self) -> bool;
    fn compact(&mut self);           // drop what edits left in the buffers

    // versions and the change log
    fn version(&self) -> Version;
    fn set_change_log_limit(&mut self, bytes: usize);     // default 4 MiB
    fn changes_since(&self, v: Version) -> Result<impl ExactSizeIterator<Item = &Patch>, LogError>;
    fn changes_since_composed(&self, v: Version) -> Result<Patch, LogError>;  // for the text
    fn last_patch(&self) -> Option<&Patch>;

    // selections: checked once, or snapped (positions from outside)
    fn cursor(&self, pos: usize) -> Result<Selection, PositionError>;
    fn select(&self, anchor: usize, head: usize) -> Result<Selection, PositionError>;
    fn selection(&self, regions: Regions) -> Result<Selection, PositionError>;
    fn cursor_near(&self, pos: usize) -> Selection;
    fn selection_near(&self, regions: Regions) -> Selection;
    fn snap(&self, regions: Regions) -> Regions;
    fn current<'t>(&self, t: &'t mut Selection) -> Result<&'t Regions, LogError>;

    // commands, undo and redo
    fn run(&mut self, t: &mut Selection, command: impl Command) -> Result<bool, LogError>;
    fn undo(&mut self, t: &mut Selection) -> Result<bool, LogError>;
    fn redo(&mut self, t: &mut Selection) -> Result<bool, LogError>;
}
```

The text changes in two places only: `run`, where the command engine
builds the step (its inverse read before the text changes), applies
it and maps the selection, and `run` records it; and `undo` and
`redo`, which apply a recorded step. Each applied patch goes to the
change log. Commands never fail on the text: their edits come from a
selection the document keeps valid, and a failure inside is a texere
bug, which panics ([ADR 4](../adr/0004-result-for-stale-input-panic-for-bugs.md)).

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

- Bounded by bytes, like history ([ADR 12](../adr/0012-history-limit-in-bytes.md)),
  with its own limit, 4 MiB by default; patches aren't shared with
  history. Past the limit the oldest patch goes and `first` moves up,
  but the newest is always kept, so one behind can always catch up.
  Version numbers are never reused, so a stamp can only fall off the
  front.
- `changes_since(v)`: the patches since `v`, nothing if `v` is
  current. `changes_since_composed(v)` composes them into one, for
  consumers of the text (a language server sends one batched change).
- `run` returns whether the text changed; the patch is `last_patch`,
  borrowed from `&self`, so it can be held while reading the text (a
  patch borrowed from `run`'s `&mut self` kept the document locked).
- Recording costs ~40 ns per edit with one cursor (8–12%), and
  nothing measurable from ten cursors up
  ([benchmarks](../benchmarks.md)).

## Tracked selections

```rust
pub struct Selection { regions: Regions, version: Version }   // fields private
```

- `doc.cursor(pos)`, `doc.select(anchor, head)` and
  `doc.selection(regions)` check the positions once (in the text, on
  char boundaries) and stamp them with the current version: from then
  on the selection is valid by construction, never checked again.
- A tracked selection is read **only through the document**:
  `doc.current(&mut t)` catches it up first, so drawing never shows
  stale positions. `run` catches its target up first too. Current
  already, either is one comparison.
- **Catching up maps through each patch** since its version, not
  through one composed patch. Where a deletion touches a position the
  two can disagree (a property test found the cases), and patch by
  patch is the reference: what mapping on every edit would have done.
  It is also cheaper: a selection is usually behind by one or two, and
  composing copies inserted text. Catching up is lazy: a view nobody
  reads pays for the edits it missed only when it is next used.
- **Positions from outside** (a click, a saved session) are snapped:
  `cursor_near` and `selection_near` can't fail. `snap` moves a position inside a char to its start and one
  past the end to the end, then merges. Goal columns are kept, so
  saved selections come back whole. `add` on a selection makes the
  new region the primary (an alt+click).
- There are **no plain values**: checking an untrusted selection
  before every run costs +9% to +43% of the cheapest motion; a tracked
  one that is current costs one version compare. The type is what
  enforces it: a selection the document can't catch up can't reach
  the engine.

## Errors

`LogError`, for `changes_since`, `current`, `run`, `undo` and `redo`:

```rust
pub enum LogError {
    TooOld,          // behind the oldest change in the log
    OtherDocument,   // another document's version or selection
}
```

For a selection that doesn't lag past the log, `run` never fails.
Failing changes nothing (no catch-up, no command, no step), so the
caller can discard, replace or snap it. A language server that is too
old resyncs: it sends the whole text.

## Undo and redo

- Undo and redo are the **document's**, not a view's: undoing in one
  view a step made in another takes that step back.
- They take the view that asked (`&mut Selection`) and **put its
  selection where the step's was**: before for undo, after for redo,
  stamped with the new version. Every other tracked selection catches
  up by mapping, as after any edit. The selection is taken for what it
  receives, never read, so they need no catch-up and can't be
  `TooOld`; one from another document is `OtherDocument`.
- Why restore and not only map: mapping moves positions, it can't
  bring back what was selected. Select `hello`, type `x`, undo:
  mapped, the caret lands after `hello`; restored, `hello` is
  selected again, and a view that scrolled away jumps back to the
  change it undid.
- Undo steps: every command that changes the text is one step, or
  joins the last one with `.step(Step::Join)`; history refuses joins
  that make no sense ([ADR 16](../adr/0016-the-caller-decides-undo-steps.md)).
  A step joins only if it starts where the last one ended, so two
  views typing in turns make separate steps.

## Using it

```rust
let mut doc = Document::from_str("hello\nworld");

// one view, one caret
let mut caret = doc.cursor(0)?;
doc.run(&mut caret, go(Right))?;
if doc.run(&mut caret, insert("x"))? {
    lsp.did_change(doc.last_patch().unwrap(), doc.text());
}
doc.undo(&mut caret)?;

// multi-cursor: more regions, merged, one pass per op
let mut cursors = Regions::cursor(0);
cursors.add(Region::cursor(6));
let mut cursors = doc.selection(cursors)?;
doc.run(&mut cursors, insert("> "))?;

// two views: each catches up by itself
let mut left = doc.cursor(0)?;
let mut right = doc.cursor(8)?;
doc.run(&mut left, insert("// "))?;          // right is now behind
let shown = doc.current(&mut right)?;        // caught up, for drawing
doc.run(&mut right, go(Down))?;

// a click: snapped, can't fail
let clicked = doc.cursor_near(click_offset);

// a language server, one batched change since it last synced
match doc.changes_since_composed(lsp.version) {
    Ok(patch) => lsp.did_change(&patch),
    Err(LogError::TooOld) => lsp.full_sync(doc.text()),
    Err(other) => unreachable!("one document per server: {other}"),
}
lsp.version = doc.version();
```

`Debug` prints summaries of the text, history and log, never their
content. The tests build an editor's keys from commands, as a keymap
would (`src/document/tests.rs`), through `TestDoc`, a document with
one tracked view (`src/document/test_doc.rs`).

## Open, not decided

- ADR 18's open "outcome": more than whether the text changed (e.g.
  whether the selection moved: vim macros stop when `fw` finds
  nothing).
- Names: `current`, `snap`, `last_patch`.
- Other tracked values (anchors, diagnostics): only selections for now.
