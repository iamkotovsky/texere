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
├── change/      Edit, ChangeSet: build, apply, map_pos, invert, compose
├── text/        PieceTree, buffers, metrics, chunk iterators
├── selection/   Selection { anchor, head }, SelectionSet
├── history/     Transaction, undo/redo, grouping
└── document/    Document = text + selections + history (editor-facing API)
```

Only `document` knows about all the others. The shared currency between
layers is the `ChangeSet`:

```
user types "!" with 2 cursors
        │
        ▼
document:  build ChangeSet from cursor positions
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
- Each buffer keeps `line_starts: Vec<usize>` (computed with `memchr`;
  the add buffer extends it on append).
- Each piece knows its line-break count (binary search in
  `line_starts`).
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
optimization: every keystroke creates N pieces. Candidates:

1. Do nothing (measure first).
2. Merge-by-copy: re-append small adjacent add-buffer pieces as one run.
3. Per-cursor append buffers.

Decide with the "100 cursors typing" benchmark.

### ChangeSet

- **Input format: edit list.** Sorted, non-overlapping
  `(range in OLD document, replacement text)`. Natural for commands and
  multi-cursor code to produce. Insert = empty range, delete = empty
  text.
- **Storage format: operation sequence** (as in Helix / CodeMirror 6):

  ```rust
  enum Operation { Retain(usize), Delete(usize), Insert(Text) }
  struct ChangeSet { ops: Vec<Operation>, len: usize, len_after: usize }
  ```

  Covers the whole document; invariants:
  `Σ Retain + Σ Delete == len`, `Σ Retain + Σ Insert.len == len_after`.
  Stored lengths catch applying a ChangeSet to the wrong document.
- Operations:
  - `apply(&str) -> String` (reference impl) and later `PieceTree::apply`.
  - `map_pos(pos, Assoc) -> pos`. `Assoc::{Before, After}` resolves
    positions exactly at an insertion point (typing cursor → `After`,
    anchors/bookmarks → `Before`). Positions inside deleted text
    collapse to the replacement edge.
  - `invert(&old_doc) -> ChangeSet` (needs the deleted text).
  - `compose(a, b)`: two-pointer walk, B consumes A's output. Used for
    undo grouping.
- `pub type Text = String;` — swap for `compact_str::CompactString`
  (small-string optimization) later if benchmarks justify it.

### Selections

- `Selection { anchor, head }` in byte offsets; cursor = empty
  selection. `SelectionSet` keeps them sorted, merges overlaps, tracks a
  primary selection.
- Mapped through each ChangeSet in a single sweep: O(K + E).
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

1. **Skeleton** — cargo lib crate, devenv, proptest harness with a
   `String` reference model.
2. **change** — `ChangeSet` (ops storage, built from edit list),
   `apply`, `map_pos`, `invert`, `compose`; tested against `String`s.
3. **text, part 1: piece table** — `Vec<Piece>`, insert / delete /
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
- The piece tree is additionally checked against the piece table.
- Tree invariants (balance, aggregate sums, UTF-8 validity of pieces)
  are checked after every operation in debug/test builds.

## References

- VS Code, "Text Buffer Reimplementation" (2018) — piece tree with
  line-start caching.
- Charles Crowley, "Data Structures for Text Sequences" (1998).
- Helix `helix-core/src/transaction.rs` — ChangeSet / Transaction.
- CodeMirror 6 `@codemirror/state` — ChangeSet and position mapping.
