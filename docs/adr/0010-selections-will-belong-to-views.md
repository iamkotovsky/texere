# 10. Selections will belong to views

Status: Superseded by [22](0022-caller-owned-selections.md).
Date: 2026-12-25.

## Context
A document can be shown in several panes, each with its own cursors,
or in none (a background buffer changed by an LSP rename). The
question came up whether `Document` should hold
`Option<SelectionSet>` for the "no cursors" case.

## Decision
Not `Option`. For now `Document` is the single-view case with one
`SelectionSet`; when splits come, selections move to per-view sets over
a shared text and history. A change in one view maps every other
view's selections through the same patch; undo restores the acting
view's selections and maps the others through the inverse.

## Alternatives
- `Option<SelectionSet>`: every command and every undo step would need
  a policy for `None`, and "no caret shown" is a drawing state anyway
  (an empty file still has a cursor at 0).

## Consequences
- Only the document layer changes when views come.
- Real editors agree: VS Code's `TextModel` and Zed's `Buffer` have no
  cursors; Helix keeps one selection per view.
- See [document](../design/document.md).
