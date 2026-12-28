# Change: `Patch`

The `change` layer (`src/change.rs` and `src/change/`): one step from a document version
to the next, the common currency between all other layers.

Decisions: [3](../adr/0003-patch-as-an-operation-sequence.md) operation sequence, [7](../adr/0007-inverse-computed-before-applying.md) inverse before applying.

## Patch: changes (done: `src/change/`)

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

## Decided

- **`TextSource` trait** (done: `change/source.rs`): read-only access
  (`len`, `is_char_boundary`, `slice_into`) for `from_edits` and
  `invert`, implemented by `str`, `String` and `PieceTree`, so `change` stays independent of `text`. `apply` stays
  unabstracted: each structure has its own.
- **Inverse computed when:** before applying, `patch.invert(&text)`
  then `text.apply(&patch)` (two passes, clean layering); done in
  `Transaction::new`. The alternative, `apply` returning the inverse in
  one pass, only if measurements ask for it.

## Open questions

- **Piece-based inverse.** Deleted text is still in the append-only
  buffers, so an inverse could reference pieces instead of copying
  text (deleting 100 MB would cost bytes, not 100 MB). Breaks layering
  (`Patch` would know pieces); decide after measuring.
