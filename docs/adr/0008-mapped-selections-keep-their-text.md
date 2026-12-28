# 8. Mapped selections keep their text (rule B)

Status: Accepted. Date: 2026-12-25.

## Context
After every change, selections are mapped through the patch. Text
inserted exactly at a selection's edge must go inside or outside it.

## Decision
A selection keeps the text it selects: its start maps `After`, its end
`Before`, so text inserted at an edge stays outside. A cursor maps
`After` (it moves past what was typed there).

## Alternatives
- Rule A, both ends `After` (or both `Before`): a selection silently
  grows over text from undo, a formatter or a collaborator.

## Consequences
- A selection only changes when its own text changes.
- Typing over a selection needs no special case: in a canonical patch
  the insert comes before the delete, so both ends land after the typed
  text and the selection collapses to a cursor there.
- The ends can never cross (checked by a `debug_assert`).
- See [selection](../design/selection.md).
