# Architecture

How texere is put together: its modules, the files, how a change flows
through the layers, and how errors are handled.

## Modules

```
texere
├── change/      Edit, Patch: build, apply, map_pos, invert, compose
├── text/        PieceTree (and PieceTable, the test model), buffers, positions
├── selection/   Selection { anchor, head, goal }, SelectionSet
├── history/     Transaction, History (undo/redo, grouping)
├── command/     go(…) motions and rules, Command, run by Document::run
└── document/    Document = text + selections + history (editor-facing API)
```

The design of each layer is in [`design/`](design/): [text](design/text.md),
[change](design/change.md), [selection](design/selection.md),
[history](design/history.md), [document](design/document.md), and the
command API, designed but not built yet: [commands](design/commands.md).

File layout: a module with tests is a folder, `mod.rs` for the code and
`tests.rs` for its tests (`src/change/`, `src/text/tree/`). Helpers
shared by several modules' tests live in `src/testing.rs`.

```
src/
├── lib.rs
├── testing.rs            proptest strategies, make_edits (#[cfg(test)])
├── change/
│   ├── mod.rs            Edit, Patch, Assoc, errors
│   ├── source.rs         TextSource (read access for from_edits / invert)
│   └── tests.rs
├── text/
│   ├── mod.rs            re-exports: PieceTree, PieceTable, Point, Bias, PositionError
│   ├── buffer.rs         BufferId, Buffer (append-only, newline offsets)
│   ├── piece.rs          Piece (24 bytes, with its line-break count)
│   ├── position.rs       Point, Bias, PositionError (shared by both)
│   ├── tree/{mod,metrics,scanner,tests}.rs   PieceTree, Metrics, Walk
│   └── table/{mod,tests}.rs          PieceTable
├── selection/{mod,tests}.rs   Selection, SelectionSet
├── history/{mod,tests}.rs     Transaction, History, grouping
├── command/{mod,motion,modifier,ops,tests}.rs   Command, SelectionOp; go, rules,
│                         actions; when, fallback; collapse
└── document/{mod,tests}.rs    Document: editing, undo/redo, selections, movement
benches/
├── common/mod.rs         Doc trait over table, tree, ropey, crop
├── text.rs               synthetic workloads
└── traces.rs, traces/    real editing traces
```

Only `document` knows about all the others. The shared currency between
layers is the `Patch`:

```
user types "!" with 2 cursors
        │
        ▼
document:  edits from the selections → Patch::from_edits(&text, …)
        ├──► history:   Transaction::new(&text, patch, …)   inverse read first
        ├──► text:      text.apply(&patch)
        ├──► selection: selections.map(&patch)
        └──► history:   record(step) or record_merged(step)
```

Start as one crate with modules; split into a workspace only if needed.

## Errors: panic vs. Result

See [ADR 4](adr/0004-result-for-stale-input-panic-for-bugs.md).

- `Result` for anything that can happen with correct code. In an editor
  stale input is normal (LSP edits or formatter output computed for an
  older version), and a panic would lose unsaved work.
- `panic!` / `unreachable!` only for broken internal invariants, i.e.
  bugs in texere itself.
- One error enum per kind of failure, listing only what that function
  can return (`EditError` for building, `ApplyError` for applying).
- `Option` where there is exactly one way to fail (`map_pos`).
