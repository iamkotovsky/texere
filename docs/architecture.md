# Architecture

How texere is put together: its modules, the files, how a change flows
through the layers, and how errors are handled.

## Modules

```
texere
├── change/      Edit, Patch: build, apply, map_pos, invert, compose
├── text/        PieceTree, buffers, positions
├── selection/   Region { anchor, head, goal }, Regions: one or more regions
├── history/     Transaction, History (undo/redo, grouping)
├── command/     Command: motions, modifiers, edit ops, then, step; the engine
└── document/    Document = text + history + change log; tracked selections
```

The design of each layer is in [`design/`](design/): [text](design/text.md),
[change](design/change.md), [selection](design/selection.md),
[history](design/history.md), [document](design/document.md), and the
command API: [commands](design/commands.md).

File layout: no `mod.rs` files. A module is a file named after it
(`src/history.rs`) holding the module's main type, its docs, its `mod`
lines and re-exports; its child modules and tests live in a folder of
the same name (`src/history/tests.rs`). Helpers shared by several
modules' tests live in `src/testing.rs`. The one `mod.rs` is
`benches/common/mod.rs`: Cargo takes every `benches/*.rs` file for a
benchmark, so shared bench code has to be a folder.

```
src/
├── lib.rs                the layers; Document, Selection, Regions, Region; prelude
├── testing.rs            proptest strategies, make_edits (#[cfg(test)])
├── change.rs             Patch, Operation, Ops: the patch and its builders
├── change/
│   ├── edit.rs           Edit, Patch::from_edits
│   ├── apply.rs          apply, invert
│   ├── map.rs            Assoc, map_pos, map_positions, map_sorted
│   ├── compose.rs        compose
│   ├── error.rs          ApplyError, EditError
│   ├── source.rs         TextSource (read access for from_edits / invert)
│   ├── tests.rs          shared test helpers
│   └── tests/            one file per concept, and props.rs
├── text.rs               re-exports: PieceTree, Scanner, Point, Bias, PositionError
├── text/
│   ├── buffer.rs         BufferId, Buffer (append-only, newline offsets)
│   ├── piece.rs          Piece (24 bytes, with its line-break count)
│   ├── position.rs       Point, Bias, PositionError
│   ├── tree.rs           PieceTree: its fields, building, compact, traits
│   └── tree/
│       ├── node.rs       Node, Child: entries inline, split, merge, borrow
│       ├── metrics.rs    Metrics (bytes, line breaks) per subtree
│       ├── lines.rs      lines and points
│       ├── boundaries.rs char boundaries, clip, position checks
│       ├── read.rs       chunks, slices, the walk over pieces
│       ├── edit.rs       insert, delete, apply, lanes
│       ├── scanner.rs    Walk, Scanner
│       ├── invariants.rs check_invariants (tests only)
│       ├── tests.rs      shared test helpers
│       └── tests/        one file per concept, and props.rs
├── selection.rs          Region: anchor, head, goal; mapping
├── selection/
│   ├── regions.rs        Regions: sorted, merged, one primary, changed in place
│   ├── tests.rs          shared test helpers
│   └── tests/            region, regions, regions_map, goal, typing, props
├── history.rs            History: record, undo/redo, limit, saved state
├── history/
│   ├── transaction.rs    Transaction: a change, its inverse, selections
│   ├── group.rs          the open group: record_merged, settle, the fold
│   ├── tests.rs          shared test helpers and models
│   └── tests/            transaction, undo, group, props
├── command.rs            Command, SelectionOp, Run, then, Step, prelude
├── command/
│   ├── motion.rs         Go, go(…), Travel: a motion end to end
│   ├── motion/
│   │   ├── heading.rs    Left, Right, Up, Down, LineStart … TextEnd
│   │   ├── rule.rs       char rules: by, over, until, through, repeat
│   │   ├── line.rs       line rules, vertical motion, goal column
│   │   └── action.rs     Move, Extend, Select, On, Side
│   ├── modifier.rs       when, fallback, times
│   ├── ops.rs            collapse, Stay
│   ├── edit.rs           insert, delete
│   ├── tests.rs          shared test helpers, the rule model
│   └── tests/            one file per concept
├── document.rs           Document: run, undo/redo, versions
└── document/
    ├── log.rs            Version, ChangeLog, LogError
    ├── selection.rs      Selection: constructors, current, snap, catching up
    ├── test_doc.rs       TestDoc: a document with one tracked view (tests only)
    ├── tests.rs          shared helpers, the CUA keys made of commands
    └── tests/            edit, steps, selections, chars, lines, home_end,
                          log, tracked, props
benches/
├── common/mod.rs         Doc trait over tree, ropey, crop
├── text.rs               synthetic workloads
├── document.rs           commands through Document, history groups
├── mixed.rs              the same commands in a program that also runs them through dyn
└── traces.rs, traces/    real editing traces
```

The lower layers depend only on `change`, plus `history` on
`selection` (a step keeps its selections); `change` reads text through
`TextSource`, so it depends on nothing. `command` and `document` tie
them together. The shared currency between layers is the `Patch`:

```
doc.run(&mut view, insert("!")) with 2 cursors
        │
        ▼
document: catch the view up (one compare if current)
command:   one edit per region → Patch::from_edits(&text, …)
        ├──► history:   Transaction::new(&text, patch, …)   inverse read first
        ├──► text:      text.apply(&patch)
        └──► selection: the view's regions mapped in place
document:  the step's selection after, then
           history.record(step), or record_merged(step) for Step::Join,
           and the patch to the change log: other views catch up from it
```

## Errors: panic vs. Result

See [ADR 4](adr/0004-result-for-stale-input-panic-for-bugs.md).

- `Result` for anything that can happen with correct code, such as
  stale input (LSP edits or formatter output computed for an older
  version).
- `panic!` / `unreachable!` only for broken internal invariants, i.e.
  bugs in texere itself.
- One error enum per kind of failure, listing only what that function
  can return (`EditError` for building, `ApplyError` for applying).
- `Option` where there is exactly one way to fail (`map_pos`).
