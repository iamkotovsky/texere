# 11. The document groups undo steps

Status: Superseded by [16](0016-the-caller-decides-undo-steps.md).
Date: 2026-12-25.

## Context
Typing a word letter by letter should undo as one step. History can
merge steps, but something must decide when.

## Decision
History only checks that a merge makes sense (nothing to redo, the
selections continue, the patches compose); the document decides when
to ask. Edits of the same kind in a row (typing, Backspace, Delete)
merge; a paste is always its own step; undo/redo and `break_group()`
(called by the application on a pause, no clock in the library) close
the group. Typing whitespace after a word starts a new step, and a step
holds at most `MAX_GROUP_EDITS` (100) edits.

## Alternatives
- Grouping inside history: history would need to know keys and time.
- No size limit: every merge composes the whole step again, so a group
  that never closed made each keystroke slower (13.8 µs after 100 000
  keys instead of 0.3 µs).

## Consequences
- Right for CUA editors, wrong for vim, where a whole insert session is
  one step; a vim-style editor couldn't get that. This is why ADR 16
  replaces it.
