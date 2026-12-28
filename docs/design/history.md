# History

The `history` layer (`src/history.rs` and `src/history/`): undo steps and their grouping.

Decisions: [11](../adr/0011-the-document-groups-undo-steps.md) grouping (superseded by [16](../adr/0016-the-caller-decides-undo-steps.md)), [12](../adr/0012-history-limit-in-bytes.md) limit in bytes.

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
- Later option: whole tree versions instead of patches (see
  [Snapshots and `Arc`](text.md#snapshots-and-arc-later)); for an undo tree
  with snapshots `Rc` would be enough.
