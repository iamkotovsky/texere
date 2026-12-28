# Change: `Patch`

The `change` layer (`src/change.rs` and `src/change/`): one step from a
document version to the next, the common currency between all other
layers.

Decisions: [3](../adr/0003-patch-as-an-operation-sequence.md) operation sequence, [7](../adr/0007-inverse-computed-before-applying.md) inverse before applying.

## Input: an edit list

`Edit<'a> { range, text: Cow<'a, str> }`, with offsets in the OLD
document; the text is borrowed when possible, so N cursors typing the
same `"a"` allocate nothing. Insert = empty range, delete = empty text.

`Patch::from_edits(doc, edits)` validates against `doc` and returns an
`EditError`: `ReversedRange`, `OutOfBounds`, `Overlap` (overlapping or
unsorted), `NotCharBoundary`. Edits must be sorted; sorting is the
caller's job. Touching edits are fine; inserts at the same offset keep
their order.

## Storage: an operation sequence

```rust
enum Op { Retain(usize), Delete(usize), Insert(usize) }   // private
struct Patch { ops: Vec<Op>, text: String, len_before, len_after }
enum Operation<'a> { Retain(usize), Delete(usize), Insert(&'a str) }
```

- The ops cover the whole document:
  `Σ Retain + Σ Delete == len_before`,
  `Σ Retain + Σ Insert.len == len_after`. The stored lengths catch a
  patch applied to the wrong document.
- All inserted text lives in one `String` in op order; an `Insert`
  stores only its length, so a patch is one allocation however many
  inserts it has. `ops()` hands out `Operation<'_>` values borrowing
  their text.
- **Canonical form**, kept by the builder (`retain` / `delete` /
  `insert`): no empty ops, no same-kind neighbours, `Insert` before an
  adjacent `Delete`. The *representation* is unique, so `==` works; the
  *meaning* isn't ("delete x, insert x" ≠ `Retain(1)`), so tests compare
  effects, not values, where that matters.
- `is_identity()` (changes nothing), `len_before()`, `len_after()`, and
  `size()`, the bytes it keeps, which history's size limit counts.

## Operations

Each is one linear walk over the ops.

- `apply(&str) -> Result<String, ApplyError>`: the reference
  implementation and test oracle. `ApplyError`: `LengthMismatch`,
  `NotCharBoundary`. `PieceTree` has its own in-place
  `apply(&mut self, &Patch)`.
- `invert(&old_doc) -> Result<Patch, ApplyError>`: needs the old
  document to re-insert the deleted text. It is computed *before* the
  patch is applied, in `Transaction::new`
  ([ADR 7](../adr/0007-inverse-computed-before-applying.md)).
- `map_pos(pos, Assoc) -> Option<usize>`, and `map_positions` for a
  sorted slice in one walk. `Assoc::{Before, After}` resolves positions
  exactly at an insertion point (a typing cursor → `After`, a bookmark
  → `Before`). Positions inside deleted text move to the end of the
  replacement; `None` if out of bounds. Sorted positions stay sorted.
- `compose(&b) -> Result<Patch, ApplyError>`: a two-pointer walk, `b`
  consuming `a`'s output. Undo of "a then b" is `inv_b.compose(&inv_a)`.

## Reading the text: `TextSource`

`from_edits` and `invert` read the document through a small trait
(`len`, `is_char_boundary`, `slice_into`), implemented by `str`,
`String` and `PieceTree`, so `change` doesn't depend on `text`.
`apply` isn't abstracted: each text type has its own.
