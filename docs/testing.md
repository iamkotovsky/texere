# Testing strategy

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
