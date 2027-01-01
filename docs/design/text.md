# Text: units, positions, piece tree

The `text` layer (`src/text.rs` and `src/text/`): what positions are,
and how the piece tree stores the text.

Decisions: [1](../adr/0001-byte-offsets-checked-at-the-boundary.md) byte offsets, [2](../adr/0002-only-newline-breaks-lines.md) only `\n` breaks lines, [5](../adr/0005-lanes-for-multi-cursor-typing.md) lanes, [6](../adr/0006-the-piece-tree-is-a-b-tree.md) B-tree, [9](../adr/0009-keep-arc-nodes-before-snapshots.md) `Arc` nodes.

## Units

- All positions are **byte offsets**; `Point { line, byte_col }` for
  2D positions.
- A `\n` belongs to the line it ends: valid columns run up to the `\n`
  (or the text's end on the last line).
- Every offset passed in is checked with a char-boundary check (O(1)
  after locating the piece). Errors: `PositionError::{OutOfBounds,
  NotCharBoundary, ReversedRange, LineOutOfBounds, ColumnOutOfBounds}`.

## Positions: from outside vs. made by the library

Positions are split by origin
([ADR 1](../adr/0001-byte-offsets-checked-at-the-boundary.md)):

- **From outside** (LSP, mouse clicks, plugins): may be wrong, checked
  once at the boundary → `Result` / `PositionError`.
- **Made by the library** (motions, `Patch::map_pos`): valid by
  construction, never fail. Code never computes `offset + 1`; it asks
  `next_char_boundary` / `prev_char_boundary`, or reads chars with a
  `Scanner`.
- **Snapped instead of failing**, for outside positions that are
  imprecise rather than wrong, such as clicks: `clip(offset, Bias)` and
  `clip_point(point, Bias)`. Below the last line → the text's end; past
  a line end → before its `\n`; inside a char → its start or end.
  `Bias` belongs to the text layer; `change::Assoc` is a different
  question (which side of an insert a position sticks to).

## UTF-8 invariant

Every piece holds complete, valid UTF-8. Inserted text is `&str`
(already valid), splits only happen at checked boundaries, and loaded
text is a `&str` too. So any concatenation of pieces is valid UTF-8,
and chunks are handed out as `&str` without re-validation.

## Line breaks

- Only `\n` is a line break; a `\r` before it is line content
  ([ADR 2](../adr/0002-only-newline-breaks-lines.md)). `line(n)` drops
  it with the `\n`: the text to draw, borrowed when the line lies in one
  piece, copied only when edits split it.
- Each buffer keeps `newlines: Vec<usize>`, the offsets of its `\n`s,
  found with `memchr`. `Buffer::append` extends it, and is the only way
  to change a buffer.
- Each piece stores its line-break count (in its padding: still 24
  bytes). A piece of newly appended text gets it from the append
  (`Piece::append`, O(1)); a part of an existing piece counts it with
  two binary searches in its buffer's `newlines`.
- Each tree node stores its subtree's `Metrics { bytes, line_breaks }`,
  so offset and line lookups are one descent, O(log n).

## Buffers

- Append-only: `Buffer::append` is the only way to change one. (A
  `String` may reallocate while growing; pieces store offsets, not
  pointers.)
- Pieces reference a `BufferId` into a `Vec<Buffer>`: buffer 0 is the
  original text, then one add buffer per lane (below). `BufferId::new`
  and `index` keep the `u32` private and fail loudly past `u32::MAX`.
- Deleted text stays in its buffer; only pieces stop pointing at it.
  `PieceTree::compact()` reclaims it: it copies the live text into one
  fresh buffer and drops the old ones.
- Typing: an insert at the end of a piece that ends at the tail of the
  insert's buffer extends that piece instead of adding one.

## Multi-cursor typing: lanes

`apply` sends the k-th insert of a `Patch` to add buffer k ("lane k"),
created on demand; a plain `insert` uses lane 0. Multi-cursor typing
makes the same inserts in the same order on every keystroke, so each
cursor's text stays contiguous in its own buffer, and its piece is
extended rather than split, without the text layer knowing about
cursors ([ADR 5](../adr/0005-lanes-for-multi-cursor-typing.md)).

- N cursors make 2N+1 pieces, however many keys are typed.
- Adding or removing a cursor shifts the lanes and costs one
  keystroke's worth of extra pieces.
- Buffers = 1 + the most inserts in one patch.

## Piece tree

A B-tree of pieces (`src/text/tree.rs`, `src/text/tree/`;
[ADR 6](../adr/0006-the-piece-tree-is-a-b-tree.md)):

- Nodes hold up to 16 entries inline (`ArrayVec`), 4 under `cfg(test)`
  so small test documents still make deep trees; at least half full
  except the root. Leaves hold pieces, internal nodes `Child { metrics,
  node }`, behind `Arc` (see [Snapshots](#snapshots)).
- Editing, reading, lines and positions, and `compact()`.
  `apply(&Patch)` checks every boundary once up front (`check_patch`,
  remembering the last leaf), then edits unchecked; inserts go to
  lanes.
- A delete cuts the touched leaf in place (`cut`); an underfull node is
  merged with a neighbour and split again if too big (`rebalance`),
  which covers both textbook cases, merge and borrow.
- Walking both ways (`tree/scanner.rs`): `Walk` keeps only the root,
  the current leaf and the piece in it (48 bytes). It steps along the
  leaf, and at a leaf's edge seeks again from the root at the offset
  where the leaf ends (`Bias::Right`, landing on the next leaf's first
  piece) or starts (`Bias::Left`, the previous leaf's last).
- `Scanner` (`texere::text::Scanner`, made by
  `PieceTree::scanner(offset)`) reads chars both ways on top of `Walk`:
  O(1) per char, no allocation; an `Iterator` over the chars ahead,
  plus `prev`, `peek`, `peek_back`, `offset`. Between two pieces it may
  stand at the end of the left one or the start of the right one (the
  same offset); each read turns to the piece on its side, so the walk
  only steps when reading crosses an edge. `peek` takes `&mut self` for
  that, as `Peekable::peek` does.
- `Debug` prints a summary (`PieceTree { len, lines, pieces, buffers
  }`), never the text; `Display` and `chunks` give the text.
- The invariants (fill, all leaves at one depth, metrics sums, pieces
  in their buffers, on char boundaries) are checked by
  `check_invariants` after operations in the tests; every operation is
  also tested against a `String`.

## Snapshots

Tree nodes sit behind `Arc` and are changed with `Arc::make_mut` on
the way down, so that a snapshot could share them. Snapshots aren't
possible yet: `PieceTree` isn't `Clone`, and its buffers aren't shared
(a growing add buffer can move bytes a snapshot's pieces point at).
What they need is in [ADR 9](../adr/0009-keep-arc-nodes-before-snapshots.md).
