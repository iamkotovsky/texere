# History

The `history` layer (`src/history.rs` and `src/history/`): undo steps
and their grouping.

Decisions: [7](../adr/0007-inverse-computed-before-applying.md) inverse before applying, [12](../adr/0012-history-limit-in-bytes.md) limit in bytes, [16](../adr/0016-the-caller-decides-undo-steps.md) the caller decides undo steps (superseding [11](../adr/0011-the-document-groups-undo-steps.md)).

## `Transaction`: one undo step

`Transaction { patch, inverse, selections_before, selections_after }`.

- `Transaction::new(text, patch, before, after)` computes the inverse
  from the old text, before the patch is applied
  ([ADR 7](../adr/0007-inverse-computed-before-applying.md)). The
  fields are private outside `history`, so the inverse always undoes
  the patch.
- The selections after are stored, not mapped: a command may leave
  them anywhere.
- `merge` composes the patches in order and the inverses in reverse
  order.
- `size()`: the bytes it keeps, its patches' and selections' content
  (`len`, not `capacity`).

## `History`: a list and a position

```text
steps:    [ A  B  C  D ]
                 ▲
              current = 2: A and B are done, C and D can be redone
```

- `undo` steps back over a step and hands it out; the caller applies
  its inverse and restores its selections before. `redo` steps
  forward; the caller applies its patch and restores its selections
  after. History never touches the text.
- `record` drops the undone steps (a change after undo starts a new
  line of history) and appends the new one.
- `Debug` prints a summary (`History { steps, current, saved,
  open_parts, size, limit }`), never the steps.

## Joining steps: `record_merged` and the open group

`record_merged` joins a change to the last step, if it can: nothing to
redo, the last step doesn't end at the save point, the selections
continue (the change starts with the selections the last step ended
with), and the text lengths meet. Otherwise it records a new step and
returns `false`. When to *ask* is the caller's choice (`Step::Join`,
[ADR 16](../adr/0016-the-caller-decides-undo-steps.md)).

A join is O(1): the change goes into an **open group**, which keeps
each part's patch and inverse and only the latest selections after.
The parts are composed once, in a balanced fold (`log₂ n` levels),
when the step is needed whole: on `undo`, `record` and `mark_saved`.

## The save point

`saved: Option<usize>` is the value of `current` at the last save; the
text is saved when `saved == Some(current)`, so undo and redo come
back to it. A change after undoing past it drops it (`None`), and
nothing joins the step that ends there. Only the path counts: typing a
char and deleting it is "modified", as in most editors.

## The size limit

History sums the steps' sizes, the open group's included, and after
recording drops the oldest steps until the rest fit the limit
(`DEFAULT_LIMIT`, 64 MiB; `set_limit`,
`Document::set_history_limit`). It never drops the newest step, so a
huge paste can still be undone, nor an undone step, since redo replays
in order. The indices shift down; a dropped save point becomes `None`
([ADR 12](../adr/0012-history-limit-in-bytes.md)).
