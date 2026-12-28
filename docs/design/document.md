# Document

The `document` layer (`src/document.rs` and `src/document/`): text, selections and history
tied together. It has no editing commands of its own: everything that
moves selections or changes the text is a command, run with
`Document::run` (see [commands](commands.md)).

Decisions: [4](../adr/0004-result-for-stale-input-panic-for-bugs.md) errors, [10](../adr/0010-selections-will-belong-to-views.md) views, [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md)–[19](../adr/0019-conditions-and-repetition.md) the command API.

- `Document { text, selections, history }` (done): keeps all three on
  the same version. The text changes only in `run` (the command engine
  makes the transaction, inverse read before applying, applies it and
  maps the selections; `run` records it) and in undo and redo, which
  apply a recorded step.
- Commands never fail: edits come from the selections, which the
  document keeps valid; a failure inside is a texere bug (panic).
- `run` returns the patch a command applied (`None`: the text didn't
  change, nothing recorded), undo and redo theirs, for the language
  server, highlighting and the view. No callbacks.
- Undo steps: every editing command is one step, or joins the last one
  with `.step(Step::Join)`; history refuses joins that make no sense
  ([ADR 16](../adr/0016-the-caller-decides-undo-steps.md)). The
  document has no grouping policy of its own any more (the word rule
  and `MAX_GROUP_EDITS` were removed); a `TypingGroups` preset may bring
  the word rule back as a command-level policy.
- Positions from outside (clicks) are clipped, not rejected (done:
  `set_selections`, `add_cursor`; inside a char → its start, past the end
  → the end, then merged). An added cursor becomes the primary.
- The editing keys of earlier versions (`move_*`, `insert`, `paste`,
  `delete_backward`, `delete_forward`, `break_group`) are gone; the
  tests build them from commands, as an editor's keymap would (see
  `src/document/tests.rs`). Two differences from the old keys: ↑ on the
  first line (↓ on the last) goes to the text edge but loses the goal
  column, and a motion that can't move keeps the selection as it was,
  goal included.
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
