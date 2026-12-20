# edbuff — plan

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
edbuff
├── change/      Edit, Changes: build, apply, map_pos, invert, compose
├── text/        PieceTree, buffers, metrics, chunk iterators
├── selection/   Selection { anchor, head }, SelectionSet
├── history/     Transaction, undo/redo, grouping
└── document/    Document = text + selections + history (editor-facing API)
```

Only `document` knows about all the others. The shared currency between
layers is the `Changes`:

```
user types "!" with 2 cursors
        │
        ▼
document:  build Changes from cursor positions
        ├──► text:      tree.apply(&cs)
        ├──► selection: sel.map(&cs, Assoc::After)
        └──► history:   push(cs, cs.invert(&old_text))
```

Start as one crate with modules; split into a workspace only if needed.

## Design decisions

### Units

- All core positions are **byte offsets**. `Point { line, byte_col }`
  for 2D positions.
- Every offset passed in is checked with a char-boundary check (O(1)
  after locating the piece). Errors: `OutOfBounds`, `NotCharBoundary`.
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
- Planned: `clip(offset, Bias)` snaps an outside position to the nearest
  boundary instead of failing (Zed's approach), for UI code.

### UTF-8 invariant

Every piece holds complete, valid UTF-8. Inserted text is `&str`
(already valid), splits only happen at checked boundaries, input files
are validated once with `std::str::from_utf8`. Therefore any
concatenation of pieces is valid UTF-8 and chunks can be handed out as
`&str` without re-validation.

### Line breaks

- Only `\n` is a line break. A `\r` before `\n` is line content;
  `line(n)` strips a trailing `\r`. This avoids the `\r\n`-split-across-
  pieces problem entirely.
- Each buffer keeps `newlines: Vec<usize>`, the offsets of its `\n`s
  (not VS Code's `line_starts`: same information shifted by one, but
  "newlines in a range" needs no ±1). `Buffer::append` extends it, and
  is the only way to change a buffer. Found with
  `str::match_indices('\n')` for now; try `memchr` when benchmarking.
- A piece's line-break count is two binary searches in its buffer's
  `newlines`.
- Each tree node stores subtree aggregates: `bytes`, `line_breaks`.
  Kept in a generic `Metrics` struct so new metrics are a local change.

### Buffers

- Append-only, never mutated: original buffer(s) + add buffer(s).
- Pieces reference `BufferId(u32)` into a `Vec<Buffer>`, not a
  hardcoded original/add pair. Enables chunked loading, chunked add
  buffers, and later per-cursor append targets.
- Start with one active add buffer.
- Optimization: inserting at the end of a piece that ends at the end of
  the add buffer extends that piece instead of creating a new one.

### Multi-cursor fragmentation (open question)

Interleaved appends from N cursors defeat the "extend last piece"
optimization: every keystroke creates N pieces. The table must be
updated on every keystroke (the user sees each char), so composing
changes in history doesn't prevent it. Candidates:

1. **Do nothing.** With the tree, 100k pieces is ~17 levels; may be
   fine. Measure first.
2. **Lanes** (preferred so far): the k-th insert of a `Changes` goes to
   add buffer k. Multi-cursor typing produces the same number of
   inserts in the same order every keystroke, so each cursor's text
   stays contiguous in its own buffer, without `text` knowing about
   cursors. Adding/removing cursors costs a few extra pieces once.
   Buffers = max simultaneous inserts.
3. **Compaction from the composed group**: when a history group
   closes, its composed `Changes` holds each cursor's typed text as one
   `Insert`; `text::compact(&Changes)` re-appends it contiguously and
   replaces the fragmented pieces. One add buffer; copies typed text
   once per group; `document` must trigger it.

Steps: `apply(&Changes)` with one add buffer → a test counting pieces
for N cursors × K keystrokes → decide with the benchmark.

Unrelated to cursors, `Vec<Buffer>` is also for capping buffer size
(a huge `String` reallocating copies everything; VS Code caps add
buffers) and for chunked loading of big files.

### Errors: panic vs. Result

- `Result` for anything that can happen with correct code. In an editor
  stale input is normal (LSP edits or formatter output computed for an
  older version), and a panic would lose unsaved work.
- `panic!` / `unreachable!` only for broken internal invariants, i.e.
  bugs in edbuff itself.
- One error enum per kind of failure, listing only what that function
  can return (`EditError` for building, `ApplyError` for applying).
- `Option` where there is exactly one way to fail (`map_pos`).

### Changes (done: `src/change.rs`)

- **Input format: edit list.** `Edit { range, text }`, offsets in the
  OLD document. Insert = empty range, delete = empty text.
  `Changes::from_edits(doc, edits)` validates against `doc` and returns
  `EditError`: `ReversedRange`, `OutOfBounds`, `Overlap` (overlapping or
  unsorted), `NotCharBoundary`. Edits must be sorted; sorting is the
  caller's job. Touching edits are fine; inserts at the same offset
  keep their order.
- **Storage format: operation sequence** (as in Helix / CodeMirror 6):

  ```rust
  enum Operation { Retain(usize), Delete(usize), Insert(Text) }
  struct Changes { ops: Vec<Operation>, len_before: usize, len_after: usize }
  ```

  Covers the whole document; invariants:
  `Σ Retain + Σ Delete == len_before`, `Σ Retain + Σ Insert.len == len_after`.
  Stored lengths catch applying `Changes` to the wrong document.
- **Canonical form**, kept by the builder (`retain` / `delete` /
  `insert`): no empty ops, no same-kind neighbours, `Insert` before an
  adjacent `Delete`. Makes the *representation* unique so `==` works.
  It does not make the *meaning* unique ("delete x, insert x" ≠
  `Retain(1)`), so tests compare effects, not values, where that matters.
- Operations:
  - `apply(&str) -> Result<String, ApplyError>`: reference
    implementation and test oracle. `ApplyError`: `LengthMismatch`,
    `NotCharBoundary`. The piece tree gets its own in-place
    `PieceTree::apply(&mut self, &Changes)`.
  - `invert(&old_doc) -> Result<Changes, ApplyError>`: needs the old
    document to re-insert deleted text.
  - `map_pos(pos, Assoc) -> Option<usize>`. `Assoc::{Before, After}`
    resolves positions exactly at an insertion point (typing cursor →
    `After`, anchors/bookmarks → `Before`). Positions inside deleted
    text move to the end of the replacement. `None` if out of bounds.
    Keeps sorted positions sorted.
  - `compose(&b) -> Result<Changes, ApplyError>`: two-pointer walk, b
    consumes a's output. Undo of "a then b" is `inv_b.compose(&inv_a)`.
- `pub type Text = String;` — swap for `compact_str::CompactString`
  (small-string optimization) later if benchmarks justify it.

### Open questions

- **`TextSource` trait.** `from_edits` and `invert` take `&str` today.
  When the piece tree exists, introduce a read-only trait (`len`,
  `is_char_boundary`, `slice_into`) implemented by `str` and
  `PieceTree`, so `change` stays independent of `text`. Not before:
  wait for the second real implementation. `apply` stays unabstracted.
- **Inverse computed when?** (A) `cs.invert(&tree)` then
  `tree.apply(&cs)`: two passes, clean layering. (B) `tree.apply(&cs)`
  returns the inverse: one pass. Start with A.
- **Piece-based inverse.** Deleted text is still in the append-only
  buffers, so an inverse could reference pieces instead of copying
  text (deleting 100 MB would cost bytes, not 100 MB). Breaks layering
  (`Changes` would know pieces); decide after measuring.

### Selections

- `Selection { anchor, head }` in byte offsets; cursor = empty
  selection. `SelectionSet` keeps them sorted, merges overlaps, tracks a
  primary selection.
- Mapped through each `Changes` in a single sweep: O(K + E).
- Goal (sticky) column handled at the document/editor level.

### History

- `Transaction { changes, inverse, selection_before, selection_after }`.
- Undo restores text and cursors.
- Consecutive typing is grouped via `compose`.
- Start with a linear stack; undo tree maybe later.
- Later option: persistent (`Arc`, path-copying) tree nodes → a
  document version is just a root pointer; cheap undo and snapshots for
  other threads. Append-only buffers make old pieces valid forever.

## Phases

1. ✅ **Skeleton** — cargo lib crate, devenv, proptest harness with a
   `String` reference model.
2. ✅ **change** — `Changes` (ops storage, built from edit list),
   `apply`, `map_pos`, `invert`, `compose`; tested against `String`s.
3. **text, part 1: piece table** ← next — `Vec<Piece>`, insert / delete /
   slice / len / line counts, `BufferId`. Lock in correctness.
4. **text, part 2: piece tree** — balanced tree (red-black) with
   `Metrics` aggregates, same API, tested against the model and the
   piece table. Line API: `line_count`, `offset_to_point`,
   `point_to_offset`, `line(n)`, chunk iterator.
5. **selection** — `Selection`, `SelectionSet`, normalize / merge / map.
6. **history** — transactions, undo/redo, typing grouping.
7. **document** — ties everything together: `add_cursor`,
   `insert_at_cursors`, `delete_backward`, `undo`, `redo`.
8. **Conversions** — char and UTF-16 columns.
9. **Benchmarks** (`criterion`) — large file load, random edits,
   100 cursors typing; decide fragmentation strategy and `Text` type.
10. **Later** — mmap loading of big files, persistent tree snapshots,
    undo tree, grapheme helpers.

## Testing strategy

- Every layer is property-tested (`proptest`) against a trivial model:
  `String` for text, `Vec<usize>` for positions.
- Generate *valid* input directly instead of filtering random input:
  random `Index` seeds become positions once the document is known
  (`raw_edits` + `make_edits` in `change.rs`).
- Prefer properties that tie operations together (`invert` undoes
  `apply`, `compose` equals applying in sequence, `map_pos` keeps the
  char under the cursor) over re-implementing each operation.
- Commit `proptest-regressions/`: failing seeds found once are re-run
  forever.
- The piece tree is additionally checked against the piece table.
- Tree invariants (balance, aggregate sums, UTF-8 validity of pieces)
  are checked after every operation in debug/test builds.

## References

- VS Code, "Text Buffer Reimplementation" (2018) — piece tree with
  line-start caching.
- Charles Crowley, "Data Structures for Text Sequences" (1998).
- Helix `helix-core/src/transaction.rs` — ChangeSet / Transaction.
- CodeMirror 6 `@codemirror/state` — ChangeSet and position mapping.
