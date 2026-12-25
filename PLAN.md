# texere — plan

A small framework for text editors: a piece-tree text buffer with
first-class multi-cursor selections and undo history. Both a learning
project and the foundation for my own editor.

## Goals

- UTF-8 text, byte-indexed internally, never split inside a code point.
- Fast offset ↔ (line, column) conversion and slicing: O(log n).
- Multi-cursor editing as a first-class operation.
- Undo/redo that restores both text and cursors.
- Layers that are independently testable and know as little about each
  other as possible.

## Non-goals (for now)

- Collaborative editing / CRDT anchors.
- Grapheme clusters and display width (editor's job; may come later as
  helpers).
- Non-UTF-8 encodings. Invalid UTF-8 input is rejected on load.
- Lone `\r` (classic Mac) line endings.

## Architecture

```
texere
├── change/      Edit, Patch: build, apply, map_pos, invert, compose
├── text/        PieceTree (and PieceTable, the test model), buffers, positions
├── selection/   Selection { anchor, head, goal }, SelectionSet
├── history/     Transaction, History (undo/redo, grouping)
└── document/    Document = text + selections + history (editor-facing API)
```

File layout: a module with tests is a folder, `mod.rs` for the code and
`tests.rs` for its tests (`src/change/`, `src/text/tree/`). Helpers
shared by several modules' tests live in `src/testing.rs`.

```
src/
├── lib.rs
├── testing.rs            proptest strategies, make_edits (#[cfg(test)])
├── change/
│   ├── mod.rs            Edit, Patch, Assoc, errors
│   ├── source.rs         TextSource (read access for from_edits / invert)
│   └── tests.rs
├── text/
│   ├── mod.rs            re-exports: PieceTree, PieceTable, Point, Bias, PositionError
│   ├── buffer.rs         BufferId, Buffer (append-only, newline offsets)
│   ├── piece.rs          Piece (24 bytes, with its line-break count)
│   ├── position.rs       Point, Bias, PositionError (shared by both)
│   ├── tree/{mod,metrics,tests}.rs   PieceTree, Metrics
│   └── table/{mod,tests}.rs          PieceTable
├── selection/{mod,tests}.rs   Selection, SelectionSet
├── history/{mod,tests}.rs     Transaction, History, grouping
└── document/{mod,tests}.rs    Document: editing, undo/redo, selections, movement
benches/
├── common/mod.rs         Doc trait over table, tree, ropey, crop
├── text.rs               synthetic workloads
└── traces.rs, traces/    real editing traces
```

Only `document` knows about all the others. The shared currency between
layers is the `Patch`:

```
user types "!" with 2 cursors
        │
        ▼
document:  edits from the selections → Patch::from_edits(&text, …)
        ├──► history:   Transaction::new(&text, patch, …)   inverse read first
        ├──► text:      text.apply(&patch)
        ├──► selection: selections.map(&patch)
        └──► history:   record(step) or record_merged(step)
```

Start as one crate with modules; split into a workspace only if needed.

## Design decisions

### Units

- All core positions are **byte offsets**. `Point { line, byte_col }`
  for 2D positions.
- Every offset passed in is checked with a char-boundary check (O(1)
  after locating the piece). Errors: `PositionError::{OutOfBounds,
  NotCharBoundary, ReversedRange, LineOutOfBounds, ColumnOutOfBounds}`.
- A `\n` belongs to the line it ends: valid columns run up to the `\n`
  (or the document end on the last line).
- Char and UTF-16 columns (UTF-16 needed for LSP) are computed by
  scanning a single line. If global char/UTF-16 offsets ever need to be
  fast, add them as extra node metrics.

### Positions: from outside vs. made by the library

Every unit has positions "inside a symbol" (bytes inside a char, chars
inside a grapheme, UTF-16 inside a surrogate pair), so switching units
doesn't remove the problem. Bytes stay; Rust, `regex` and tree-sitter
all speak bytes. Instead, positions are split by origin:

- **From outside** (LSP, mouse clicks, plugins): may be wrong, checked
  once at the boundary → `Result` / `PositionError`.
- **Made by the library** (cursor movement, `map_pos`, search): valid
  by construction, never fail. Cursors never compute `offset + 1`; they
  ask `next_char_boundary` / `prev_char_boundary` (later grapheme
  versions, in `document`, via `unicode-segmentation`).
- **Snapping instead of failing** (Zed's approach), for outside
  positions that are imprecise rather than wrong, e.g. mouse clicks:
  `clip(offset, Bias)` and `clip_point(point, Bias)`. Below the last
  line → document end; past a line end → before its `\n`; inside a
  char → its start or end. `Bias` is separate from `change::Assoc` on
  purpose (different meaning, and `text` doesn't depend on `change`
  for it).

### UTF-8 invariant

Every piece holds complete, valid UTF-8. Inserted text is `&str`
(already valid), splits only happen at checked boundaries, input files
are validated once with `std::str::from_utf8`. Therefore any
concatenation of pieces is valid UTF-8 and chunks can be handed out as
`&str` without re-validation.

### Line breaks

- Only `\n` is a line break. A `\r` before `\n` is line content; a
  future `line(n)` getter strips a trailing `\r`. This avoids the
  `\r\n`-split-across-pieces problem entirely.
- Each buffer keeps `newlines: Vec<usize>`, the offsets of its `\n`s
  (not VS Code's `line_starts`: same information shifted by one, but
  "newlines in a range" needs no ±1). `Buffer::append` extends it, and
  is the only way to change a buffer. Found with `memchr` (SIMD).
- Each piece stores its line-break count (in its padding: still 24
  bytes). A new piece of appended text gets it from the append
  (`Piece::append`, O(1)); a part of an existing piece counts it with
  two binary searches in its buffer's `newlines`.
- Each tree node stores subtree aggregates: `bytes`, `line_breaks`.
  Kept in a generic `Metrics` struct so new metrics are a local change.

### Buffers

- Append-only, never mutated: `Buffer::append` is the only way to
  change one. (A `String` may reallocate while growing; fine, pieces
  store offsets, not pointers.)
- Pieces reference a `BufferId` into a `Vec<Buffer>`: buffer 0 is the
  original, then one add buffer per lane (below). `BufferId::new` /
  `index` keep the `u32` private and fail loudly past `u32::MAX`.
- Deleted text stays in its buffer; only pieces stop pointing at it.
  `PieceTree::compact()` is the way to reclaim it: it copies the live
  text into one fresh buffer and drops the old ones.
- Typing optimization: inserting at the end of a piece that ends at the
  tail of the insert's buffer extends that piece instead of adding one.

### Multi-cursor fragmentation (solved: lanes)

With one shared add buffer, N cursors' text interleaves (`a₁ a₂ a₃ b₁
b₂ b₃ …`), no piece can be extended, and every keystroke adds N pieces:
N·(K+1)+1 after K keystrokes (measured: 100 cursors × 100 keys ≈ 10k
pieces). Composing changes in history doesn't help, because the table
is updated on every keystroke.

**Lanes** (implemented): `PieceTable::apply` sends the k-th insert of a
`Patch` to add buffer k, created on demand; plain `insert` uses lane
0. Multi-cursor typing produces the same number of inserts in the same
order every keystroke, so each cursor's text stays contiguous in its
own buffer, without `text` knowing about cursors. Result: 2N+1 pieces
for any K. Adding/removing cursors shifts lanes and costs one
keystroke's worth of extra pieces. Buffers = 1 + max simultaneous
inserts. Tested in `table/tests.rs` (`type_with_cursors`); the
`#[ignore]`d `fragmentation_table` prints the numbers.

Alternative kept in mind: **compaction from the composed group** (when
a history group closes, re-append each cursor's typed text, which the
composed `Patch` already holds, and replace the fragmented pieces).

Later uses of `Vec<Buffer>`: capping buffer size (a huge `String`
reallocating copies everything; VS Code caps add buffers) and chunked
loading of big files.

### Errors: panic vs. Result

- `Result` for anything that can happen with correct code. In an editor
  stale input is normal (LSP edits or formatter output computed for an
  older version), and a panic would lose unsaved work.
- `panic!` / `unreachable!` only for broken internal invariants, i.e.
  bugs in texere itself.
- One error enum per kind of failure, listing only what that function
  can return (`EditError` for building, `ApplyError` for applying).
- `Option` where there is exactly one way to fail (`map_pos`).

### Patch: changes (done: `src/change/`)

- **Input format: edit list.** `Edit<'a> { range, text: Cow<'a, str> }`,
  offsets in the OLD document; the text is borrowed when possible, so N
  cursors typing the same `"a"` allocate nothing. Insert = empty range,
  delete = empty text.
  `Patch::from_edits(doc, edits)` validates against `doc` and returns
  `EditError`: `ReversedRange`, `OutOfBounds`, `Overlap` (overlapping or
  unsorted), `NotCharBoundary`. Edits must be sorted; sorting is the
  caller's job. Touching edits are fine; inserts at the same offset
  keep their order.
- **Storage format: operation sequence** (as in Helix / CodeMirror 6):

  ```rust
  enum Op { Retain(usize), Delete(usize), Insert(usize) }   // private
  struct Patch { ops: Vec<Op>, text: String, len_before, len_after }
  enum Operation<'a> { Retain(usize), Delete(usize), Insert(&'a str) }
  ```

  Covers the whole document; invariants:
  `Σ Retain + Σ Delete == len_before`, `Σ Retain + Σ Insert.len == len_after`.
  Stored lengths catch applying `Patch` to the wrong document.
  All inserted text lives in one `String` in op order; an `Insert`
  stores only its length. One allocation per `Patch` instead of one
  per insert. `ops()` hands out `Operation<'_>` values borrowing their
  text.
- **Canonical form**, kept by the builder (`retain` / `delete` /
  `insert`): no empty ops, no same-kind neighbours, `Insert` before an
  adjacent `Delete`. Makes the *representation* unique so `==` works.
  It does not make the *meaning* unique ("delete x, insert x" ≠
  `Retain(1)`), so tests compare effects, not values, where that matters.
- Operations:
  - `apply(&str) -> Result<String, ApplyError>`: reference
    implementation and test oracle. `ApplyError`: `LengthMismatch`,
    `NotCharBoundary`. The text structures have their own in-place
    `apply(&mut self, &Patch)`.
  - `invert(&old_doc) -> Result<Patch, ApplyError>`: needs the old
    document to re-insert deleted text.
  - `map_pos(pos, Assoc) -> Option<usize>`. `Assoc::{Before, After}`
    resolves positions exactly at an insertion point (typing cursor →
    `After`, anchors/bookmarks → `Before`). Positions inside deleted
    text move to the end of the replacement. `None` if out of bounds.
    Keeps sorted positions sorted.
  - `compose(&b) -> Result<Patch, ApplyError>`: two-pointer walk, b
    consumes a's output. Undo of "a then b" is `inv_b.compose(&inv_a)`.

### Piece tree (done: `src/text/tree/`)

The text structure `Document` uses. A B-tree of pieces (not the
red-black tree first planned: B-tree nodes hold many entries side by
side, which suits the cache):

- Nodes hold up to 16 entries inline (`ArrayVec`), 4 under `cfg(test)`
  so small test documents still make deep trees; at least half full
  except the root. Leaves hold pieces, internal nodes `Child { metrics,
  node }`. Nodes sit behind `Arc` (see "Snapshots and `Arc`").
- `Metrics { bytes, line_breaks }` per subtree: offset and line lookups
  are one descent, O(log n).
- The same API as the table (edit, read, lines, positions), plus
  `compact()`. `apply(&Patch)` checks every boundary once up front
  (`check_patch`, remembering the last leaf), then edits unchecked;
  inserts go to lanes as in the table.
- A delete cuts the touched leaf in place (`cut`); an underfull node is
  merged with a neighbour and split again if too big (`rebalance`), which
  covers both textbook cases, merge and borrow.
- Invariants (fill, all leaves at one depth, metrics sums, pieces in
  their buffers, on char boundaries) are checked by `check_invariants` after operations in the
  tests; every operation is also tested against a `String` and against
  the table.

### Piece table (done: `src/text/table/`)

Kept as a simple second implementation: a test model for the tree and a
benchmark baseline. `Vec<Piece>` with `Piece { buffer, start, len }`;
O(pieces) lookups (`locate`). Invariants (checked by
`check_invariants` in tests): no empty pieces, pieces inside their
buffer and on char boundaries, cached `len` correct, `newlines` in sync.

- Edit: `insert(offset, &str)`, `delete(range)`,
  `apply(&Patch)` (validates everything first, then edits, so an
  error leaves the table untouched; sends inserts to lanes).
- Read: `len`, `chunks()`, `chunks_in(range)` (borrowed `&str`, no
  empty chunks), `slice(range)`, `Display` / `to_string`.
- Lines: `line_count`, `offset_to_point`, `point_to_offset`.
- Positions: `is_char_boundary`, `next_char_boundary`,
  `prev_char_boundary` (defined for any offset, never fail), `clip`,
  `clip_point`.
- Internals: a boundary offset belongs to the piece that *starts*
  there (`locate` → `inner == 0` means "at a boundary"); `Span` +
  `touched()` locate a range's pieces for `delete` and `chunks_in`.

### Decided

- **`TextSource` trait** (done: `change/source.rs`): read-only access
  (`len`, `is_char_boundary`, `slice_into`) for `from_edits` and
  `invert`, implemented by `str`, `String`, `PieceTable` and
  `PieceTree`, so `change` stays independent of `text`. `apply` stays
  unabstracted: each structure has its own.
- **Inverse computed when:** before applying, `patch.invert(&text)`
  then `text.apply(&patch)` (two passes, clean layering); done in
  `Transaction::new`. The alternative, `apply` returning the inverse in
  one pass, only if measurements ask for it.

### Open questions

- **Piece-based inverse.** Deleted text is still in the append-only
  buffers, so an inverse could reference pieces instead of copying
  text (deleting 100 MB would cost bytes, not 100 MB). Breaks layering
  (`Patch` would know pieces); decide after measuring.

### Selections

- `Selection { anchor, head, goal }` in byte offsets (done); cursor =
  empty selection. `SelectionSet` (done) keeps them sorted, merges
  collisions, tracks a primary selection, is never empty. `edits(text)`
  turns it into the edits of typing; `transform(f)` changes every
  selection and merges again (snapping, movement).
- Mapping keeps the selected text (done: `Selection::map`): text
  inserted exactly at an edge stays outside, so the start maps `After`,
  the end `Before`; a cursor maps `After` (moves past typed text). A
  selection only changes when its own text changes, so it never silently
  grows over text from undo, a formatter or a collaborator. Typing over
  a selection needs no special case: the insert comes before the delete
  in a canonical patch, so both ends land after the typed text and the
  selection collapses to a cursor there. The ends can never cross.
- `SelectionSet` merge rules (done): cursors at the same place, overlapping
  selections (union, direction of the left one), and a cursor inside or
  at the edge of a selection (it disappears) merge; two non-empty
  selections that only touch stay apart (two deliberate choices). A
  merged selection is primary if any part was. `new(primary, others)`
  makes an empty set or a dangling primary index impossible.
- Mapped through each `Patch` in a single sweep: O(K + E) (done:
  `SelectionSet::map`, one `map_positions` walk for all starts with
  `After` and one for all ends with `Before`, then merged again).
  Tested against mapping each selection on its own.
- Goal (sticky) column (done: `Selection::goal`, `with_goal`): on
  each selection, as Zed and Helix do, so it travels with merges and
  sorting. An intention, not a position: mapping, merging and building a
  selection anew forget it; part of `==`. Counted in chars for now; one
  measuring place, so display cells (tab width, `unicode-width`) can
  replace it. Soft-wrapped (visual) movement is the view's job: it knows
  the layout and puts the result in with `set_selections`.
  `move_up`/`move_down(extend)` done: first/last line → text start/end
  (goal kept), a plain move collapses a selection from its start/end;
  columns are measured only in `line_and_column` and `offset_at_column`.

### Document

- `Document { text, selections, history }` (done): keeps all three on
  the same version. Every change goes through one private `change`:
  make the transaction (inverse read before applying), apply to the
  text, map the selections, record. Undo and redo apply a step the same
  way.
- Commands never fail: edits come from the selections, which the
  document keeps valid; a failure inside is a texere bug (panic).
- Every command returns the patch it applied (undo: the inverse), for
  the language server, highlighting and the view. No callbacks.
- A patch that changes nothing (typing "" at cursors) is not recorded.
- Grouping policy here, not in history (done): edits of the same kind in
  a row (typing, Backspace, Delete) make one step; `paste` is always its
  own step (`insert` and `paste` make the same edits, only grouping
  differs); undo/redo end a group; pauses via `break_group()` called by
  the application, so no clock in the library. A moved cursor ends a
  group through history's continuity check. Typing whitespace after
  something else starts a new step (undo one word at a time), and a step
  holds at most `MAX_GROUP_EDITS` (100) edits, which also bounds the cost
  of merging (see "Grouping cost").
- Positions from outside (clicks) are clipped, not rejected (done:
  `set_selections`, `add_cursor`; inside a char → its start, past the end
  → the end, then merged). An added cursor becomes the primary.
- Movement by chars (done: `move_left`/`move_right(extend)`): a cursor
  moves one char (stays at an edge); a selection collapses to its start
  or end instead of moving; with `extend` the head moves and the anchor
  stays. Each is a `SelectionSet::transform`. Up/down with a goal
  column: see "Selections".
- Commands so far: `insert`, `paste`, `delete_backward`,
  `delete_forward`, `undo`, `redo`, `break_group`, `set_selections`,
  `add_cursor`, `move_left`, `move_right`, `move_up`, `move_down`,
  `move_line_start`, `move_line_end`, `move_text_start`,
  `move_text_end`. Home/End are plain (column 0, not the first
  non-blank char) and collapse a selection at their target.
- Selections belong to a view, not to the document (later). A document
  can be shown in several panes, each with its own cursors, or in none
  (a background buffer changed by an LSP rename). Not `Option<SelectionSet>`:
  every command and step would need a policy for `None`, and "no caret
  shown" is a drawing state anyway (an empty file still has a cursor at
  0). Real editors split text from cursors: VS Code's `TextModel` has no
  cursors (each editor widget has its own), Zed's `Buffer` none (the
  `Editor` has them), Helix keeps one selection per view in the document
  (`HashMap<ViewId, Selection>`; no views, no entries). For texere, when
  splits come: per-view selection sets over a shared text and history; a
  change made in one view maps every other view's selections through the
  same patch (`SelectionSet::map`), undo restores the acting view's
  selections and maps the others through the inverse. Only the document
  layer changes; for now `Document` is the single-view case.

### Snapshots and `Arc` (later)

Tree nodes sit behind `Arc` (`Arc::make_mut` on the way down), meant
for cheap snapshots: cloning a tree would clone the root pointer, and
later edits copy only the nodes on their path. Kept for now, but it
buys nothing yet:

- `PieceTree` is not `Clone`.
- The buffers are not shared: `buffers: Vec<Buffer>` belongs to the
  tree, and an add buffer that grows can reallocate and move bytes a
  snapshot's pieces point at.
- History does not need it: it keeps patches, not tree versions.

What it is for: another thread reading a version while the user keeps
typing.

- Saving: writing a big file to a slow disk can take 100 ms or more
  (Helix clones its rope, O(1), and writes it from a background task).
- Syntax highlighting: parsing a big file takes milliseconds (Zed parses
  on a background thread from a snapshot).
- Search, word count, a git diff gutter: they scan the whole text.

Ropey and crop both have `Arc` nodes and O(1) clones for this. The
alternative is copying the text out: a few ms and 10 MB of memory for a
10 MB file, fine for saving, wasteful for highlighting every keystroke.

Cost: one atomic compare-exchange per tree level per edit (`make_mut`
checks the count), about 3–4 × 20 cycles against ~1600 for a
keystroke, so an estimated 0–5%; 16 bytes of counters per ~400-byte
node. `Box` costs nothing; `Rc` is a plain check but single-threaded.

To make snapshots real, when the document layer needs a background
reader:

- buffers in storage that never moves: e.g. an append-only list of
  `Arc<str>` blocks, so old pieces stay valid while new text is added
  (append-only buffers already make old pieces valid forever, as long
  as the bytes stay put);
- `impl Clone for PieceTree` (root pointer, shared buffers), and
  `Send + Sync` checks;
- measure `Arc` vs `Box` (trace replays and multi-cursor, pinned with
  `taskset -c 2`) to know the price;
- `compact()` on the live tree then must not free what a snapshot uses
  (shared blocks do that by themselves).

### History

- `Transaction { patch, inverse, selections_before, selections_after }`
  (done). The inverse is computed when the transaction is made, from the
  old document (only it holds the deleted text). The selections after
  are stored, not mapped: a command may leave them anywhere. `merge`
  composes the patches in order and the inverses in reverse order.
- `History` (done): one `Vec<Transaction>` and an index `current`
  (steps before it done, after it redoable) instead of two stacks; undo
  and redo move the index, `record` truncates after it. It hands out
  transactions and never touches the text. Linear: a change after undo
  drops the redo steps; an undo tree maybe later.
- Grouping (done: `History::record_merged`): merges into the last step
  only with nothing to redo, when the selections continue (before ==
  last after), and when the patches compose. History knows no time or
  keys; the document decides when to ask (same kind of edit, no pause,
  within a word).
- Saved marker: `saved: Option<usize>`, the value of `current` at the
  last save; saved means `saved == Some(current)`, so undo and redo come
  back to it. A change after undoing past it drops it (`None`), and no
  edit merges into the step that ends in it. `Document::mark_saved`
  closes the open group; `is_modified` is `!is_saved`. Only the path
  counts: typing a char and deleting it is "modified" (as in most
  editors).
- Size limit in bytes (`DEFAULT_LIMIT`, 64 MiB; `set_limit`,
  `Document::set_history_limit`): history sums `Transaction::size`
  (content of patches and selections, `len` not `capacity`) and, after
  recording, drops the oldest steps until the rest fit. Never the newest
  (one huge paste can still be undone) and never an undone step (redo
  replays in order). Indices shift; a saved step dropped means `None`.
  Bytes rather than a step count, because a count doesn't bound memory.
- Later option: whole tree versions instead of patches (see "Snapshots
  and `Arc`"); for an undo tree with snapshots `Rc` would be enough.

## Phases

1. ✅ **Skeleton** — cargo lib crate, devenv, proptest harness with a
   `String` reference model.
2. ✅ **change** — `Patch` (ops storage, built from edit list),
   `apply`, `map_pos`, `invert`, `compose`; tested against `String`s.
3. ✅ **text, part 1: piece table** — `Vec<Piece>`, insert / delete /
   slice / len / line counts, `BufferId`, offset ↔ point, char-boundary
   navigation, clip, `apply(&Patch)`, multi-cursor lanes.
4. ✅ **text, part 2: piece tree** — a B-tree with `Metrics`
   aggregates, same API as the table plus `compact()`, tested against
   the model and the table.
5. ✅ **selection** — `Selection` (with goal column), `SelectionSet`,
   merge rules, mapping, `edits`, `transform`.
6. ✅ **history** — `Transaction`, linear `History`, grouping.
7. ✅ **document** — editing, undo/redo with grouping, selections from
   outside, movement by char and line.
8. ✅ **Benchmarks** (`criterion`) — load, edits, line lookups, cursors,
   reading, real editing traces, `ropey` and `crop` as baselines;
   profiled and tuned (see the Benchmarks section).
9. **Next** — small, in roughly this order:
   - movement by word (and "smart" Home), with a definition of word chars;
   - ✅ the saved marker in history (`is_modified`);
   - ✅ a size limit for history (bytes);
   - an API review before publishing: re-exports in `lib.rs`, public
     fields (`Selection` `#[non_exhaustive]`?), docs and examples;
   - `line(n)` (without its `\n`, and a trailing `\r`).
10. **Conversions** — char and UTF-16 columns (UTF-16 for LSP);
    display cells (tab width, wide chars) for the goal column.
11. **Later** — views (per-view selections), real snapshots, compaction
    policy, mmap loading of big files, undo tree, grapheme helpers.

## Benchmarks (`benches/`)

Two benchmark files share one interface, `benches/common`'s `Doc`
trait, implemented for the table, the tree, `ropey` and `crop`, so
every workload runs on all four (`insert/tree/1000`,
`insert/crop/1000`...). A check before the benchmarks makes sure all
four end with the same text and line numbers.

- `benches/text.rs`: synthetic workloads. A seeded xorshift `Rng`, a
  1 MiB document cut up by scattered inserts (`fragmented(edits)`,
  about 2 pieces per edit in a piece structure; a rope doesn't
  fragment), and 100 fixed random offsets instead of one position
  (one position is a sample of one, kept warm in the cache).
- `benches/document.rs`: commands through `Document` (typing a word
  and undoing it, typing and undoing a char, up/down, left/right,
  Home/End) with 1 to 1000 cursors, one per line. Every workload keeps
  a steady state (one undo step, or there and back again), so
  iterations are alike and history doesn't grow.
- `benches/traces.rs`: real editing sessions replayed keystroke by
  keystroke from an empty document, the traces published rope
  benchmarks use (`benches/traces/`, ASCII-only variants from
  josephg/editing-traces, CC BY 4.0, attribution in its README).
  Each replay is checked once against the recorded final text.

### Results (laptop, December 2026)

Editing traces, whole replay:

| trace | edits | table | tree | ropey | crop |
|---|---|---|---|---|---|
| automerge-paper | 259,778 | 314 ms | 30.0 ms | 36.3 ms | 15.8 ms |
| seph-blog1 | 137,993 | 169 ms | 15.6 ms | 20.0 ms | 9.0 ms |
| rustcode | 40,173 | 18.0 ms | 5.9 ms | 7.3 ms | 3.7 ms |
| sveltecomponent | 19,749 | 5.5 ms | 2.6 ms | 3.1 ms | 1.1 ms |
| friendsforever | 26,078 | 15.6 ms | 2.7 ms | 3.4 ms | 1.0 ms |
| clownschool | 23,182 | 21.6 ms | 2.5 ms | 3.1 ms | 0.96 ms |

The tree takes about 115 ns per edit, crop about 60, ropey 140. (The
tree started at 40.3 ms on automerge-paper, see "Profiling".)

Synthetic workloads, measured before profiling (the tree's edits are
now about 25% faster, loading 27%):

| | table | tree | ropey | crop |
|---|---|---|---|---|
| load 1 MiB (now) | 200 µs | 199 µs | 408 µs | 149 µs |
| 100 insert + delete, 200k pieces | 43.7 ms | 32 µs | 33 µs | 16 µs |
| 100 line lookups, 200k pieces | 190 ms | 17.6 µs | 11.1 µs | 9.4 µs |
| keystroke + backspace, 100 cursors | 6.8 ms | 45 µs | 53 µs | 29 µs |
| keystroke + backspace, 1000 cursors | 71 ms | 1.05 ms | 0.68 ms | 0.57 ms |
| continuous typing, 1000 cursors | 24 ms | 0.38 ms | 0.50 ms | 0.52 ms |
| read everything, 200 pieces | 0.47 µs | 0.77 µs | 9.1 µs | 6.0 µs |
| read everything, 200k pieces | 0.49 ms | 1.75 ms | 16 µs | 14 µs |

What it says:

- Where the piece design was meant to win, it does: continuous typing
  with lanes, and reading a lightly edited document.
- Edits and lookups cost about 2× crop's. crop's leaves are 2 KB gap
  buffers in a shallow tree; ours hold 16 short pieces, so the tree
  is deeper and each edit touches more nodes.
- Reading a heavily edited document is ~100× slower than a rope,
  which never fragments, until `compact()` (see
  "Fragmentation").

### Document commands

Per command, P-core (`taskset -c 2`), 1 MiB document, cursors one per
line (`benches/document.rs`):

| command | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| type a word (8 keys) + undo | 3.7 µs | 23.7 µs | 196 µs | 2.65 ms |
| type a char + undo | 370 ns | 3.0 µs | 29 µs | 415 µs |
| down + up | 397 ns | 3.9 µs | 40 µs | 399 µs |
| right + left | 119 ns | 487 ns | 4.1 µs | 40 µs |
| End + Home | 203 ns | 2.0 µs | 21 µs | 207 µs |

About 0.3 µs per cursor per keystroke; a vertical move costs about as
much as a keystroke. Not because of `chunks_in`: checking its start in
the walk that finds it (one walk less) measured no change. callgrind
shows `line_start` at 49% of the instructions, nearly all binary
searches: the benchmark's fresh document is one 1 MiB piece, so every
line lookup searches its 17 000 newline offsets, twice (`newlines_in`
looks up both ends), about 10 searches per cursor and move. Fixed
in part: `line_start` does one search (`Buffer::nth_newline_from`), the
document asks only for the line start when it needs a column, and the
walk to the goal column stops at the `\n` instead of looking up the line
end. About 4 searches are left per cursor and move (`line_of` needs two);
down + up went from 578 ns to 397 ns per cursor, End + Home from 224 to
203 ns.

**Grouping cost.** Merging a keystroke into the open undo step composes
the whole step again (`Transaction::merge`), copying all the text typed
in it: O(group) per keystroke, quadratic over a group. Fine for words
(8 keys: nothing to see), but a group that never closes gets slower:
13.8 µs per keystroke after 100 000 keys in one step, against 0.3 µs as
a step of its own. Fixed by bounding steps: the document closes them at
word boundaries and after `MAX_GROUP_EDITS` (100) edits; now about
0.6 µs per keystroke however long typing goes on. (The alternative,
composing an open group once when it closes, would keep steps unbounded
but needs an "open group" state in history; not needed while steps stay
small.)

### Fragmentation and `compact()`

Real editing fragments a document heavily. Replaying the traces ends
with one piece per 5 to 40 bytes (typing extends pieces, but every
insert into existing text and every backspace away from the end of
the typed run splits one):

| trace | final size | pieces | bytes per piece |
|---|---|---|---|
| automerge-paper | 105 KB | 5,755 | 18 |
| seph-blog1 | 57 KB | 6,250 | 9 |
| rustcode | 65 KB | 2,419 | 27 |
| sveltecomponent | 18 KB | 450 | 41 |
| friendsforever | 21 KB | 3,046 | 7 |
| clownschool | 21 KB | 3,868 | 5.5 |

So the `fragmented` fixtures are not exaggerated: 1,000 random edits
leave ~500 bytes per piece, better than any trace. Costs: reading
hands out thousands of tiny chunks, pieces take more memory than the
text (24 bytes each: 138 KB of pieces for automerge-paper's 105 KB),
the tree gets deeper, and the add buffers keep every byte ever typed.

`PieceTree::compact()` copies the text into one fresh buffer, as one
piece: reading is then ~25 ns however the document was edited (one
chunk), and the old buffers are freed. Measured (one-off program; a
criterion benchmark would rebuild a fragmented tree per iteration):

| document | read before | compact |
|---|---|---|
| automerge-paper | 26.5 µs | 0.25 ms |
| rustcode | 12.1 µs | 0.12 ms |
| 1 MiB, 1,000 edits | 22.6 µs | 0.85 ms |
| 1 MiB, 100,000 edits | 2.27 ms | 7.07 ms |

About 1 ms per MB, 5× a load; likely page faults on the fresh buffer
and freeing the old tree (not profiled). Fine at save time for usual
files; for very large files compact single fragmented leaves instead
(copy a leaf's small pieces into one), incrementally.

When to compact is the `document` layer's policy, not the tree's: on
save, when idle, or when bytes per piece drop below a threshold.

### Cursor scaling

Keystroke + backspace per cursor (20k pieces). Valgrind's cache
simulation (`--cache-sim=yes`, on a small harness that builds only
this fixture) showed constant instructions per cursor but L1 misses
rising, 76-84% of them in boundary checks: every check walks from the
root, and with many cursors the checks run in separate passes over all
cursors (`from_edits`, `check_patch`, then each edit checked again),
so each pass finds the leaves evicted again.

| change | 10 cursors | 100 | 1000 |
|---|---|---|---|
| before | 574 ns | 824 ns | 1376 ns |
| `apply` checks each boundary once (`check_patch`), edits skip it | ~510 | ~540 | ~1045 |
| `check_patch` remembers the leaf of the last end | ~494 | ~503 | ~1003 |

What is left, from 100 to 1000 cursors, is the L1 cache (`perf stat`
on a performance core): L1 misses go from 0.4 to 40 per cursor
keystroke and instructions per cycle from 3.96 to 2.03, while TLB and
last-level misses stay negligible. A keystroke at 1000 cursors touches
~1000 leaves, their lane buffers and the patch, far more than the
48 KB L1; every structure pays that (crop: ~576 ns per cursor).
Merging the remaining passes (checking inside the edit, no separate
check in `from_edits`) is the only lever left; not worth it for now.

### Profiling (valgrind's callgrind)

`debug = "line-tables-only"` in `[profile.bench]` keeps function and
line names in the optimized build. To count one replay exactly:

```sh
valgrind --tool=callgrind \
  --toggle-collect='traces::replay::<texere::text::tree::PieceTree>' \
  <traces bench binary> --bench --profile-time 1 automerge-paper/crop
callgrind_annotate --inclusive=yes callgrind.out.<pid>
```

(Selecting crop's benchmark while collecting only inside the tree's
`replay` counts the single correctness-check replay of the tree. The
binary path is printed by `cargo bench --no-run`; the demangled
function names by `nm -C`.)

Changes, automerge-paper (instructions per replay, time):

| change | instructions | time |
|---|---|---|
| start | 626.5M | 40.3 ms |
| `Piece::append`: an inserted piece's line breaks come from the append, no binary search | 544.5M | 33.6 ms |
| `cut` in place: a delete touches only the affected pieces | 506.7M | 30.2 ms |
| `memchr` for newlines in `Buffer::append` (load −27%) | 514.8M | 30.0 ms |

Tried and dropped:

- Checking char boundaries during the edit's own descent instead of a
  separate `locate` walk: −4% instructions, but time −2…−7% on short
  traces and +2% on automerge-paper. The checking walk visits the
  same nodes the edit visits next, so the edit finds them in cache:
  many instructions, little time.
- Counting a split piece's line breaks by scanning up to 64 bytes
  near its ends instead of binary searching: deletes −7%
  instructions, but net time ±2–4%.

Lessons:

- Instructions are not time. Removing mispredicted binary searches
  saved more time than instructions; removing a walk over cached
  nodes saved instructions but little time. Always time it too.
- rustc splits the crate into codegen units; inlining across them is
  weaker. An unrelated change can move a small hot function out of
  line (+2% on inserts once). `#[inline]` on small functions called
  from other modules makes that independent of the split.
- `#[inline(never)]` on helpers, in a profiling build only, shows
  costs that inlining otherwise hides in their callers.
- On this laptop, differences under ~3% are within noise and code
  layout effects; balanced power mode varies more than power saving.
- The CPU (Core Ultra 5 225H) has performance cores (0-3: 48 KB L1,
  3 MB L2), efficiency cores (4-11: 32 KB L1) and low-power cores
  (12-13), and the OS moves a benchmark between them. Pin runs to a
  performance core for stable numbers: `taskset -c 2 cargo bench ...`.
- `perf stat -e cycles,instructions,L1-dcache-load-misses,dTLB-load-misses,LLC-load-misses`
  (in the dev shell) reads the real counters; use the `cpu_core` lines.

### To do

- **Compaction policy and leaf compaction**: `compact()` exists (see
  above); when to call it belongs to the `document` layer. For very
  large files, compact single fragmented leaves incrementally. Reading
  a fragmented tree without compacting is still ~9 ns per piece (the
  table ~2.5 ns): leaves are scattered in memory.
- **The structural gap to crop** (~2× on edits): larger leaves, or a
  cached last-edit position (a "finger") so local edits skip the
  descent. A design discussion, not a micro-optimization.
- **The tests cover width 4 only.** At 16 the proptests pass, but
  their documents are too small for deep trees, and the unit tests
  assume width-4 shapes. Consider a cfg flag for larger random
  documents at the release width.
- **Table: boundary checks cost more than the edit.** Not worth
  fixing if the table stays only as a test model.
- Still to measure: a 10 MB file, memory use (counting allocator).

## Testing strategy

- Every layer is property-tested (`proptest`) against a trivial model:
  `String` for text, `Vec<usize>` for positions.
- Generate *valid* input directly instead of filtering random input:
  random `Index` seeds become positions once the document is known
  (`raw_edits` + `make_edits` in `src/testing.rs`).
- One property per feature. Build shared random state with a strategy
  (`edited_table()`: a table cut up by random inserts/deletes plus its
  `String` model) instead of one big property checking everything: a
  failure then names the feature, and shrinking has less to do.
- Assert piece *layout* (`chunks()`), not only text, where structure
  matters (typing optimization, lanes).
- Prefer properties that tie operations together (`invert` undoes
  `apply`, `compose` equals applying in sequence, `map_pos` keeps the
  char under the cursor) over re-implementing each operation.
- Commit `proptest-regressions/`: failing seeds found once are re-run
  forever.
- The piece tree is additionally checked against the piece table.
- Tree invariants (fill, aggregate sums, pieces on char boundaries) are
  checked by `check_invariants` after operations in the tests.
- Layers above text get a model of their own: the history and document
  tests keep every version of the text in a list (undo = one back);
  edits and movement are redone by hand on a `String` (`typed_by_hand`,
  `moved_by_hand`), not through the code under test.
- Make sure the generator reaches the interesting cases: `text()` picks
  any char and almost never a `\n`, so tests about lines use
  `lines_text()`.

## References

- VS Code, "Text Buffer Reimplementation" (2018) — piece tree with
  line-start caching.
- Charles Crowley, "Data Structures for Text Sequences" (1998).
- Helix `helix-core/src/transaction.rs` — ChangeSet / Transaction.
- CodeMirror 6 `@codemirror/state` — ChangeSet and position mapping.
- Zed — selections with a goal (`SelectionGoal`), snapping (`clip`),
  text separate from editors.
- ropey, crop — rope baselines; josephg/editing-traces — real editing
  sessions for benchmarks.
