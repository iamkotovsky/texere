# 13. Mechanism in texere, policy in the editor

Status: Accepted. Date: 2026-12-26.

## Context
Next on the plan was movement by word. But a "word" means different
things in VS Code, vim (`w` vs `W`, `iskeyword`) and helix, and so do
motions, what a cursor is, and what makes one undo step. Building one
version into the library would make it fit one editor.

## Decision
texere gives what every editor needs: text, patches, selections and
their mapping, history, a reading position over the text, and a fast,
easy way to describe commands. What keys mean is the editor's choice.
The test: would two editors want it to work differently? If so, texere
offers the building blocks, and maybe an optional default, never the
only version.

## Alternatives
- Ship one command set (CUA) in `Document`: fine for one editor, and
  every other editor fights it.
- Text only, like ropey: every editor rebuilds selections, mapping and
  history, which are the hard parts.

## Consequences
- Word movement, smart Home and the word-boundary undo rule leave the
  core; they'll come back as optional `presets`.
- `Document`'s `move_*`/`delete_*`/`paste` become commands built on the
  public API (ADR 14).
- Undo grouping becomes the caller's decision (ADR 16).
