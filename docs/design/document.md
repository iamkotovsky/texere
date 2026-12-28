# Document

The `document` layer (`src/document.rs` and `src/document/`): text,
selections and history tied together. It has no editing commands of
its own: everything that moves selections or changes the text is a
command, run with `Document::run` (see [commands](commands.md)).

Decisions: [4](../adr/0004-result-for-stale-input-panic-for-bugs.md) errors, [10](../adr/0010-selections-will-belong-to-views.md) views, [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md)–[20](../adr/0020-times-on-every-op.md) the command API.

## One version of everything

`Document { text, selections, history }` keeps all three describing
the same version:

- the selections always fit the text: inside it, on char boundaries;
- the last step done in the history ends in exactly this text.

So the text changes in two places only: `run`, where the command
engine builds the step (its inverse read before the text changes),
applies it and maps the selections, and `run` records it; and `undo`
and `redo`, which apply a recorded step and restore its selections.

Commands never fail: their edits come from the selections, which the
document keeps valid. A failure inside is a texere bug, and panics
([ADR 4](../adr/0004-result-for-stale-input-panic-for-bugs.md)).

## What it offers

- `run(command)` returns the patch the command applied, or `None` if
  the text didn't change (then nothing is recorded); `undo` and `redo`
  return the patch they applied. That is what the language server,
  highlighting and the view follow: there are no callbacks
  ([ADR 18](../adr/0018-a-change-log-instead-of-callbacks.md) plans a
  change log on top).
- Undo steps: every command that changes the text is one step, or
  joins the last one with `.step(Step::Join)`; history refuses joins
  that make no sense ([ADR 16](../adr/0016-the-caller-decides-undo-steps.md)).
  The document has no grouping policy of its own.
- `mark_saved` and `is_modified` (see [the save point](history.md#the-save-point)),
  `set_history_limit`, and read access: `text()`, `selections()`,
  `history()`.
- **Positions from outside are snapped, not rejected:**
  `set_selections` and `add_cursor` move a position inside a char to
  its start and one past the end to the end, then merge. Goal columns
  are kept, so saved selections come back whole. An added cursor
  becomes the primary.
- `Debug` prints summaries of the text and history, never their
  content.

The tests build an editor's keys from commands, as a keymap would
(`src/document/tests.rs`).

## Views

For now `Document` is the single-view case: one `SelectionSet`. When
splits come, selections move to per-view sets over a shared text and
history; a change in one view maps every other view's selections
through the same patch, and undo restores the acting view's selections
and maps the others through the inverse
([ADR 10](../adr/0010-selections-will-belong-to-views.md)).
