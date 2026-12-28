# 4. `Result` for stale input, panic for bugs

Status: Accepted. Date: 2026-12-20.

## Context
An editor receives positions and edits computed for an older version
of the text (LSP, formatters). That's normal, not a bug, and a panic
would lose unsaved work.

## Decision
- `Result` for anything that can happen with correct code, with one
  error enum per kind of failure, listing only what that function can
  return (`EditError`, `ApplyError`, `PositionError`).
- `Option` where there is exactly one way to fail (`map_pos`).
- `panic!` only for broken internal invariants: bugs in texere.
- Document commands never fail: they build edits from selections the
  document keeps valid.

## Alternatives
- Panicking on bad input (as slice indexing does): simple, but loses
  work on a stale LSP edit.
- One crate-wide error enum: callers can't see which errors a function
  really returns.

## Consequences
- Callers handle exactly the errors that can occur.
- Commands use `expect` with a reason; a failure there is a texere bug.
