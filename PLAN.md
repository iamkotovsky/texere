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
├── change/      Edit, Changes: build, apply, map_pos, invert, compose
├── text/        PieceTable (later PieceTree), buffers, positions
├── selection/   Selection { anchor, head }, SelectionSet
├── history/     Transaction, undo/redo, grouping
└── document/    Document = text + selections + history (editor-facing API)
```

File layout: a module with tests is a folder, `mod.rs` for the code and
`tests.rs` for its tests (`src/change/`, `src/text/table/`). Helpers
shared by several modules' tests live in `src/testing.rs`.

```
src/
├── lib.rs
├── testing.rs            proptest strategies, make_edits (#[cfg(test)])
├── change/{mod,tests}.rs
├── text/
│   ├── mod.rs            re-exports: PieceTable, Point, Bias, PositionError
│   ├── buffer.rs         BufferId, Buffer (append-only, newline offsets)
│   ├── position.rs       Point, Bias, PositionError (shared with the tree)
│   └── table/{mod,tests}.rs
└── selection.rs, history.rs, document.rs   (stubs)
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
  is the only way to change a buffer. Found with
  `str::match_indices('\n')` for now; try `memchr` when benchmarking.
- A piece's line-break count is two binary searches in its buffer's
  `newlines`.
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
- Typing optimization: inserting at the end of a piece that ends at the
  tail of the insert's buffer extends that piece instead of adding one.

### Multi-cursor fragmentation (solved: lanes)

With one shared add buffer, N cursors' text interleaves (`a₁ a₂ a₃ b₁
b₂ b₃ …`), no piece can be extended, and every keystroke adds N pieces:
N·(K+1)+1 after K keystrokes (measured: 100 cursors × 100 keys ≈ 10k
pieces). Composing changes in history doesn't help, because the table
is updated on every keystroke.

**Lanes** (implemented): `PieceTable::apply` sends the k-th insert of a
`Changes` to add buffer k, created on demand; plain `insert` uses lane
0. Multi-cursor typing produces the same number of inserts in the same
order every keystroke, so each cursor's text stays contiguous in its
own buffer, without `text` knowing about cursors. Result: 2N+1 pieces
for any K. Adding/removing cursors shifts lanes and costs one
keystroke's worth of extra pieces. Buffers = 1 + max simultaneous
inserts. Tested in `table/tests.rs` (`type_with_cursors`); the
`#[ignore]`d `fragmentation_table` prints the numbers.

Alternative kept in mind: **compaction from the composed group** (when
a history group closes, re-append each cursor's typed text, which the
composed `Changes` already holds, and replace the fragmented pieces).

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

### Changes (done: `src/change/`)

- **Input format: edit list.** `Edit<'a> { range, text: Cow<'a, str> }`,
  offsets in the OLD document; the text is borrowed when possible, so N
  cursors typing the same `"a"` allocate nothing. Insert = empty range,
  delete = empty text.
  `Changes::from_edits(doc, edits)` validates against `doc` and returns
  `EditError`: `ReversedRange`, `OutOfBounds`, `Overlap` (overlapping or
  unsorted), `NotCharBoundary`. Edits must be sorted; sorting is the
  caller's job. Touching edits are fine; inserts at the same offset
  keep their order.
- **Storage format: operation sequence** (as in Helix / CodeMirror 6):

  ```rust
  enum Op { Retain(usize), Delete(usize), Insert(usize) }   // private
  struct Changes { ops: Vec<Op>, text: String, len_before, len_after }
  enum Operation<'a> { Retain(usize), Delete(usize), Insert(&'a str) }
  ```

  Covers the whole document; invariants:
  `Σ Retain + Σ Delete == len_before`, `Σ Retain + Σ Insert.len == len_after`.
  Stored lengths catch applying `Changes` to the wrong document.
  All inserted text lives in one `String` in op order; an `Insert`
  stores only its length. One allocation per `Changes` instead of one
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
    `apply(&mut self, &Changes)`.
  - `invert(&old_doc) -> Result<Changes, ApplyError>`: needs the old
    document to re-insert deleted text.
  - `map_pos(pos, Assoc) -> Option<usize>`. `Assoc::{Before, After}`
    resolves positions exactly at an insertion point (typing cursor →
    `After`, anchors/bookmarks → `Before`). Positions inside deleted
    text move to the end of the replacement. `None` if out of bounds.
    Keeps sorted positions sorted.
  - `compose(&b) -> Result<Changes, ApplyError>`: two-pointer walk, b
    consumes a's output. Undo of "a then b" is `inv_b.compose(&inv_a)`.

### Piece table (done: `src/text/table/`)

`Vec<Piece>` with `Piece { buffer, start, len }`; O(pieces) lookups
(`locate`), which the tree will make O(log n). Invariants (checked by
`check_invariants` in tests): no empty pieces, pieces inside their
buffer and on char boundaries, cached `len` correct, `newlines` in sync.

- Edit: `insert(offset, &str)`, `delete(range)`,
  `apply(&Changes)` (validates everything first, then edits, so an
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
3. ✅ **text, part 1: piece table** — `Vec<Piece>`, insert / delete /
   slice / len / line counts, `BufferId`, offset ↔ point, char-boundary
   navigation, clip, `apply(&Changes)`, multi-cursor lanes.
4. **text, part 2: piece tree** ← next — balanced tree (red-black) with
   `Metrics` aggregates, same API, tested against the model and the
   piece table. Line API: `line_count`, `offset_to_point`,
   `point_to_offset`, `line(n)`, chunk iterator.
5. **selection** — `Selection`, `SelectionSet`, normalize / merge / map.
6. **history** — transactions, undo/redo, typing grouping.
7. **document** — ties everything together: `add_cursor`,
   `insert_at_cursors`, `delete_backward`, `undo`, `redo`.
8. **Conversions** — char and UTF-16 columns.
9. **Benchmarks** (`criterion`) — large file load, random edits,
   100 cursors typing (see the Benchmarks section); still to check:
   `memchr` for loading.
10. **Later** — mmap loading of big files, persistent tree snapshots,
    undo tree, grapheme helpers.

## Benchmarks (in progress: `benches/text.rs`)

Fixtures are random but reproducible: a seeded xorshift `Rng`, a 1 MiB
document cut up by scattered inserts (`fragmented(edits)`, about
2 pieces per edit), and 100 fixed random offsets instead of one
position (one position is a sample of one, kept warm in the cache).

Results so far (laptop, per operation):

| | table | tree (first) | tree (now) |
|---|---|---|---|
| load 1 MiB | ~270–318 µs | ~265–316 µs | same |
| insert + delete, 200 → 200k pieces | 0.35 µs → 443 µs | 0.51 → 0.86 µs | 0.21 → 0.32 µs |
| `offset_to_point`, 200 → 200k pieces | 2.2 µs → 1.9 ms | 0.17 → 0.38 µs | 0.13 → 0.18 µs |
| keystroke, 1000 cursors, 20k pieces | 24 ms | 1.43 ms | 0.44 ms |
| read everything, 200k pieces | 0.49 ms | 13.8 ms | 1.98 ms |

"Now" is after: `map_positions`, entries stored inline in nodes
(`ArrayVec`, one allocation and one pointer hop per node), line
breaks stored in each piece (fits in its padding: still 24 bytes),
and `MAX_ENTRIES` = 16 outside tests (4, 8, 16, 32 benchmarked; 32
reads faster but slows lookups and single-cursor typing).

The tree now beats the table at every size for edits and lookups.
The table only wins full reads of fragmented documents, by ~4×.

Found and fixed: moving N cursors with `map_pos` was O(N²) per
keystroke (80% of a 1000-cursor keystroke on the tree). Now
`Changes::map_positions` maps sorted positions in one pass; it is the
building block for mapping a `SelectionSet`.

To investigate later:

- **Per-cursor cost still grows with the cursor count**: 0.21 µs per
  cursor at 1 cursor, 0.44 µs at 1000 (`typing`); `multi_cursor`
  shows the same ~2× without any `map_pos`. Hypothesis: the working
  set (1000 leaves, paths and lane buffers per keystroke) no longer
  fits in cache. Check with a profiler counting cache misses (`perf`,
  from Nix via `devenv.nix`).
- **Reading the whole tree on fragmented documents** (`read_all`):
  ~10 ns per piece at 200k pieces, the table ~2.5 ns (was 72 ns
  before inline nodes and width 16). Leaves are allocated in random
  order by scattered inserts, so a walk in document order misses the
  cache once per leaf. Left to try: a compacting rebuild that copies
  the tree into freshly allocated, ordered nodes.
- **The tests cover width 4 only.** At 16 the proptests pass, but
  their documents are too small for deep trees, and the unit tests
  assume width-4 shapes. Consider a cfg flag to run larger random
  documents at the release width.
- **Table: boundary checks cost more than the edit** (each
  `is_char_boundary` is an O(pieces) `locate`), and `offset_to_point`
  runs a binary search per piece. Not worth fixing if the table
  stays only as a test model.

Still to measure: a 10 MB file, memory use (counting allocator),
maybe `ropey` as an outside baseline.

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
- Tree invariants (balance, aggregate sums, UTF-8 validity of pieces)
  are checked after every operation in debug/test builds.

## References

- VS Code, "Text Buffer Reimplementation" (2018) — piece tree with
  line-start caching.
- Charles Crowley, "Data Structures for Text Sequences" (1998).
- Helix `helix-core/src/transaction.rs` — ChangeSet / Transaction.
- CodeMirror 6 `@codemirror/state` — ChangeSet and position mapping.
