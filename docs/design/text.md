# Text: units, positions, piece tree

The `text` layer: what positions are, how text is stored, and the two
text structures (`src/text/`).

Decisions: [1](../adr/0001-byte-offsets-checked-at-the-boundary.md) byte offsets, [2](../adr/0002-only-newline-breaks-lines.md) only `\n` breaks lines, [5](../adr/0005-lanes-for-multi-cursor-typing.md) lanes, [6](../adr/0006-the-piece-tree-is-a-b-tree.md) B-tree, [9](../adr/0009-keep-arc-nodes-before-snapshots.md) `Arc` nodes.

## Units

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

## Positions: from outside vs. made by the library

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

## UTF-8 invariant

Every piece holds complete, valid UTF-8. Inserted text is `&str`
(already valid), splits only happen at checked boundaries, input files
are validated once with `std::str::from_utf8`. Therefore any
concatenation of pieces is valid UTF-8 and chunks can be handed out as
`&str` without re-validation.

## Line breaks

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

## Buffers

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

## Multi-cursor fragmentation (solved: lanes)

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

## Piece tree (done: `src/text/tree/`)

The text structure `Document` uses. A B-tree of pieces (not the
red-black tree first planned: B-tree nodes hold many entries side by
side, which suits the cache):

- Nodes hold up to 16 entries inline (`ArrayVec`), 4 under `cfg(test)`
  so small test documents still make deep trees; at least half full
  except the root. Leaves hold pieces, internal nodes `Child { metrics,
  node }`. Nodes sit behind `Arc` (see
  [Snapshots and `Arc`](#snapshots-and-arc-later)).
- `Metrics { bytes, line_breaks }` per subtree: offset and line lookups
  are one descent, O(log n).
- The same API as the table (edit, read, lines, positions), plus
  `compact()`. `apply(&Patch)` checks every boundary once up front
  (`check_patch`, remembering the last leaf), then edits unchecked;
  inserts go to lanes as in the table.
- A delete cuts the touched leaf in place (`cut`); an underfull node is
  merged with a neighbour and split again if too big (`rebalance`), which
  covers both textbook cases, merge and borrow.
- Walking both ways (`tree/scanner.rs`, for the `Scanner` of the
  command API): `Walk` keeps only the root, the current leaf and the
  piece in it (48 bytes). It steps along the leaf, and at a leaf's edge
  seeks again from the root at the offset where the leaf ends
  (`Bias::Right`, landing on the next leaf's first piece) or starts
  (`Bias::Left`, the previous leaf's last). A stored path would make
  that O(1) amortized, but held inline it is copied whole on every
  move: 780 bytes made each scanner, and a motion, several times
  slower (see "Command budget" in docs/benchmarks.md).
- `Scanner` (public, `texere::text::Scanner`, made by
  `PieceTree::scanner(offset)`): reads chars both ways on top of `Walk`,
  O(1) per char, no allocation; an `Iterator` over the chars ahead, plus
  `prev`, `peek`, `peek_back`, `offset`. Between two pieces it may stand
  at the end of the left one or the start of the right one (the same
  offset); each read turns to the piece on its side, so the walk only
  steps when reading crosses an edge. `peek` takes `&mut self` for that,
  as `Peekable::peek` does.
- Invariants (fill, all leaves at one depth, metrics sums, pieces in
  their buffers, on char boundaries) are checked by `check_invariants` after operations in the
  tests; every operation is also tested against a `String` and against
  the table.

## Piece table (done: `src/text/table/`)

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

## Snapshots and `Arc` (later)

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
