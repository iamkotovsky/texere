# Architecture Decision Records

One short file per decision that is hard to reverse, or that someone
will ask "why?" about later. The design files in [`../design/`](../design/)
say how things work *now*; these records say *why*, and what was
rejected.

Rules:

- One decision per file, numbered in the order the decisions were made:
  `NNNN-what-was-decided.md`.
- Append-only. An accepted record isn't rewritten; when a decision
  changes, a new record supersedes it, and the old one only gets its
  status line updated ("Superseded by 0016").
- Status: **Proposed** (the direction is set, the design isn't),
  **Accepted** (decided; may not be implemented yet), **Superseded**.

Records 1–12 were written down afterwards (on 2026-12-28) from the plan
and the commits; their dates are when the decision was made.

## Template

```markdown
# N. <What was decided>

Status: Accepted. Date: YYYY-MM-DD.

## Context
What forced a decision.

## Decision
What we do.

## Alternatives
What else was considered, and why it lost.

## Consequences
What follows, good and bad.
```

## Index

| # | decision | status |
|---|---|---|
| [1](0001-byte-offsets-checked-at-the-boundary.md) | Byte offsets, checked once at the boundary | Accepted |
| [2](0002-only-newline-breaks-lines.md) | Only `\n` breaks lines | Accepted |
| [3](0003-patch-as-an-operation-sequence.md) | A patch is an operation sequence | Accepted |
| [4](0004-result-for-stale-input-panic-for-bugs.md) | `Result` for stale input, panic for bugs | Accepted |
| [5](0005-lanes-for-multi-cursor-typing.md) | Lanes for multi-cursor typing | Accepted |
| [6](0006-the-piece-tree-is-a-b-tree.md) | The piece tree is a B-tree | Accepted |
| [7](0007-inverse-computed-before-applying.md) | The inverse is computed before applying | Accepted |
| [8](0008-mapped-selections-keep-their-text.md) | Mapped selections keep their text (rule B) | Accepted |
| [9](0009-keep-arc-nodes-before-snapshots.md) | Keep `Arc` nodes before snapshots exist | Accepted |
| [10](0010-selections-will-belong-to-views.md) | Selections will belong to views | Superseded by 22 |
| [11](0011-the-document-groups-undo-steps.md) | The document groups undo steps | Superseded by 16 |
| [12](0012-history-limit-in-bytes.md) | The history limit counts bytes | Accepted |
| [13](0013-mechanism-in-texere-policy-in-the-editor.md) | Mechanism in texere, policy in the editor | Accepted |
| [14](0014-commands-are-descriptions-run-in-one-pass.md) | Commands are descriptions, run in one pass | Accepted |
| [15](0015-command-vocabulary.md) | The command vocabulary | Accepted |
| [16](0016-the-caller-decides-undo-steps.md) | The caller decides undo steps | Accepted |
| [17](0017-runtime-commands-dynamic-outside-static-inside.md) | Runtime commands: dynamic outside, static inside | Accepted |
| [18](0018-a-change-log-instead-of-callbacks.md) | A change log instead of callbacks | Accepted |
| [19](0019-conditions-and-repetition.md) | Names for conditions and repetition | Accepted |
| [20](0020-times-on-every-op.md) | `times` on every op | Accepted |
| [21](0021-or-end-keeps-the-goal-at-the-edge.md) | `or_end`: the text's edge as part of a vertical move | Accepted |
| [22](0022-caller-owned-selections.md) | Selections are owned by the caller | Accepted, amended by 23 |
| [23](0023-a-selection-is-a-set-of-regions.md) | A selection is a set of regions | Accepted |
