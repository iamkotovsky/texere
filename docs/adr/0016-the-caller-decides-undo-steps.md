# 16. The caller decides undo steps

Status: Accepted (implemented, but for the `TypingGroups` preset). Date:
2026-12-27.
Supersedes [11](0011-the-document-groups-undo-steps.md).

## Context
The document closed undo steps itself, at word boundaries and after
100 edits (ADR 11). That suits VS Code and not vim, where an insert
session is one step. Grouping is policy (ADR 13).

## Decision
Every command carries `Step::New` (the default) or `Step::Join`, set on
the command (`.step(…)`), not on the call. History still refuses a join
that makes no sense: something was undone, the cursor moved in between,
or the step ends at the save point. Commands that only change
selections never touch history. The word-boundary rule moves to an
optional preset (`TypingGroups`).

## Alternatives
- `begin_group`/`end_group` calls: state that every command path must
  keep balanced.
- A policy trait the document calls: callbacks inside a `&mut` borrow,
  and more machinery than one enum.
- `doc.run_joined(cmd)`: the decision belongs to the command, which may
  be built and stored in a keymap.

## Consequences
- vim (`Join` during an insert session) and CUA (`TypingGroups`) both
  fit, and the document knows neither.
- Groups can be long, so merging must be cheap: lazy composition
  (compose once when a group closes) is required, and replaces
  `MAX_GROUP_EDITS`.
