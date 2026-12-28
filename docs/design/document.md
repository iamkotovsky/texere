# Document

The `document` layer (`src/document/`): text, selections and history
tied together; the editor-facing API today. The command API that is
to replace its commands is designed in [commands](commands.md).

Decisions: [4](../adr/0004-result-for-stale-input-panic-for-bugs.md) errors, [10](../adr/0010-selections-will-belong-to-views.md) views, [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md)–[19](../adr/0019-conditions-and-repetition.md) the command API.

- `Document { text, selections, history }` (done): keeps all three on
  the same version. Every change goes through one private `change`:
  make the transaction (inverse read before applying), apply to the
  text, map the selections, record. Undo and redo apply a step the same
  way.
- Commands never fail: edits come from the selections, which the
  document keeps valid; a failure inside is a texere bug (panic).
- Every command returns the patch it applied (undo: the inverse), for
  the language server, highlighting and the view. No callbacks.
- A patch that changes nothing (typing "" at cursors) is not recorded.
- Grouping policy here, not in history (done): edits of the same kind in
  a row (typing, Backspace, Delete) make one step; `paste` is always its
  own step (`insert` and `paste` make the same edits, only grouping
  differs); undo/redo end a group; pauses via `break_group()` called by
  the application, so no clock in the library. A moved cursor ends a
  group through history's continuity check. Typing whitespace after
  something else starts a new step (undo one word at a time), and a step
  holds at most `MAX_GROUP_EDITS` (100) edits, which also bounds the cost
  of merging (see "Grouping cost" in
  [Document commands](../benchmarks.md#document-commands)).
- Positions from outside (clicks) are clipped, not rejected (done:
  `set_selections`, `add_cursor`; inside a char → its start, past the end
  → the end, then merged). An added cursor becomes the primary.
- Movement by chars (done: `move_left`/`move_right(extend)`): a cursor
  moves one char (stays at an edge); a selection collapses to its start
  or end instead of moving; with `extend` the head moves and the anchor
  stays. Each is a `SelectionSet::transform`. Up/down with a goal
  column: see [Selections](selection.md).
- Commands so far: `insert`, `paste`, `delete_backward`,
  `delete_forward`, `undo`, `redo`, `break_group`, `set_selections`,
  `add_cursor`, `move_left`, `move_right`, `move_up`, `move_down`,
  `move_line_start`, `move_line_end`, `move_text_start`,
  `move_text_end`. Home/End are plain (column 0, not the first
  non-blank char) and collapse a selection at their target.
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
