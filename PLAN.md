# texere — plan

A small framework for text editors: a piece-tree text buffer with
first-class multi-cursor selections and undo history. Both a learning
project and the foundation for my own editor.

This file is the roadmap: what is done, what is being worked on, what
comes later. A task is ticked in the same commit as the work. The *why*
and *how* live in the docs:

| doc | what's in it |
|---|---|
| [docs/architecture.md](docs/architecture.md) | modules, files, how a change flows, errors |
| [docs/design/](docs/design/) | one file per layer: [text](docs/design/text.md), [change](docs/design/change.md), [selection](docs/design/selection.md), [history](docs/design/history.md), [document](docs/design/document.md), [commands](docs/design/commands.md) |
| [docs/adr/](docs/adr/) | decision records: why things are the way they are, and what was rejected |
| [docs/benchmarks.md](docs/benchmarks.md) | how we measure, results, profiling, lessons |
| [docs/testing.md](docs/testing.md) | testing strategy and lessons |
| [docs/references.md](docs/references.md) | papers, editors and libraries we learned from |

## Goals

- UTF-8 text, byte-indexed internally, never split inside a code point.
- Fast offset ↔ (line, column) conversion and slicing: O(log n).
- Multi-cursor editing as a first-class operation.
- Undo/redo that restores both text and cursors.
- Layers that are independently testable and know as little about each
  other as possible.
- Mechanism, not policy: texere gives every editor the building blocks
  (text, selections, history, a fast way to run commands); what keys
  mean is the editor's choice ([commands](docs/design/commands.md)).

## Non-goals (for now)

- Collaborative editing / CRDT anchors.
- Non-UTF-8 encodings. Invalid UTF-8 input is rejected on load.
- Lone `\r` (classic Mac) line endings.

## Done

- [x] **Skeleton**: cargo lib crate, devenv, proptest harness with a
  `String` reference model.
- [x] **change**: `Patch` (ops storage, built from an edit list),
  `apply`, `map_pos`, `invert`, `compose`, `is_identity`.
- [x] **text, piece table**: insert, delete, slice, lines, offset ↔
  point, char-boundary navigation, `clip`, `apply(&Patch)`, lanes.
- [x] **text, piece tree**: a B-tree with `Metrics`, the table's API plus
  `compact()`, `line_of`, `line_start`, `line_range`.
- [x] **selection**: `Region` with a goal column, `Regions` (one or
  more regions), merge rules, mapping, `edits`, `transform`.
- [x] **history**: `Transaction`, linear `History`, grouping, saved
  marker, size limit in bytes.
- [x] **document**: editing, undo/redo with grouping (word boundaries,
  `MAX_GROUP_EDITS`), selections from outside, movement by char and
  line, Home/End, `mark_saved`/`is_modified`.
- [x] **benchmarks**: text structures against ropey and crop, real
  editing traces, `Document` commands; profiled and tuned.

## Now: the command API

Designing how editors describe commands, so that motions are easy to
write and still fast ([commands](docs/design/commands.md)).

- [x] Sketch: principle, layers, terms and grammar, gallery (CUA, vim,
  helix, Emacs), runtime-built commands, speed budget.
- [x] Settle the modifier names: `otherwise`, `fallback`, `by` (a rule) /
  `repeat` / `times` ([ADR 19](docs/adr/0019-conditions-and-repetition.md)).
- [x] Move the decisions into `docs/design/commands.md`; the sketch is
  gone.
- [x] `Scanner` in the text layer:
  - [x] a two-way piece walk (`Walk`, `tree/scanner.rs`), (later without a
    stored path, see below); tested against the list of pieces;
  - [x] `Scanner` on top: chars both ways, `peek`, `peek_back`,
    `offset`; an `Iterator`; tested against a `String`;
  - [x] a micro-benchmark, fresh and fragmented documents
    ([results](docs/benchmarks.md#scanner));
  - [x] tune: the piece text kept in the scanner, an ASCII fast path,
    one descent per seek.
- [x] Motions and selection ops (`go`, rules, actions, modifiers) and
  `Document::run`; the existing movement rebuilt on them, with
  `benches/document.rs` within 10% of today:
  - [x] `go(Right|Left)` with `by`, `over`, `until`, `through`, the move
    action; a sealed `Command`; `Document::run` (`src/command/`);
  - [x] actions: `extend`, `select`, `on(Start | End | Anchor)`; the
    Shift+arrow budget: +9.3% (+10.0% with one codegen unit);
  - [x] measure the budget with `codegen-units = 1` (`[profile.bench]`):
    →← +6.2%, Shift+→← +8.5% at 1000 cursors;
  - [x] the budget benchmark: `go(Right)`/`go(Left)` against
    `move_right`/`move_left` ([4.8× over](docs/benchmarks.md#command-budget-gorightgoleft-against-the-arrows));
  - [x] make a scanner cheap to create: no stored path in the walk,
    the seek path inlined: 4.8× → 1.6× the arrows;
  - [x] the rest of the budget: `#[inline]` on `Go::apply`, `Go::run`,
    `transform`: within 10% at every cursor count (+9.4% at 1000);
  - [x] `Up`/`Down` with the goal column (`Travel`, `LineRule`): fail on
    the first/last line; 37% faster than `move_up`/`move_down`;
  - [x] line targets: `LineStart`, `LineEnd`, `TextStart`, `TextEnd`
    (`ScanHeading`): rules after the jump scan into the text; 22% faster
    than End/Home at 1000 cursors;
  - [x] modifiers, part 1: `SelectionOp`, `when`/`otherwise`, `fallback`
    (unchanged = the same anchor and head), `collapse`, `Side::Head`;
    the CUA arrows from parts match `move_left`/`move_right` (property
    test) at +9%;
  - [x] modifiers, part 2: `repeat` (motions that step; a failed round
    is undone), `times` (any selection op);
- [x] Lazy undo groups in history: joined changes kept as parts,
  composed once in a balanced fold when the step is needed whole.
- [x] Edit ops: `insert`, `delete`; a command is one undo step, `run`
  returns its patch (`None`: the text didn't change).
- [x] `then`: undo goes back to the selections the command started
  with (kept, not copied), redo to where it ended; a `prelude`.
- [x] `Step::New`/`Join`: `.step(…)` on every command, joins refused by
  history as before (an undo, a cursor moved, the save point).
- [x] Backspace from parts was 16% over budget with one cursor (one
  extra pass): one region inline, everything in place (ADR 23): 386 ns
  for Backspace + undo, from 507.
- [x] Remove the old commands from `Document` (`move_*`, `delete_*`,
  `insert`, `paste`, `break_group`) and `MAX_GROUP_EDITS` with the word
  rule; their tests now build the keys from commands.
- [x] ↑ on the first line (↓ on the last) kept the goal column in the
  old key: `go(Up).or_end()` goes to the edge as a vertical move
  ([ADR 21](docs/adr/0021-or-end-keeps-the-goal-at-the-edge.md)).
- [x] Remove `PieceTable`: the tree is tested against a `String`, and
  benchmarked against ropey and crop.
- [x] Commands built at runtime: a `Box<dyn Command>` runs by reference
  (`impl Command for &C`); `benches/mixed.rs` runs every command static
  and through `dyn`, within 3% or 2 ns of each other.
- [ ] `.boxed()` as a shorthand, and `impl Command for Box<dyn Command>`
  so a boxed command runs without `&*`.

## Next

- [x] API review before publishing: `Selection` (held, stamped) and
  `Regions` (its geometry), made by `doc.cursor`/`select`/`selection`;
  root re-exports and `texere::prelude`; `#[non_exhaustive]` on `Region`
  and the errors; `From<&str>` for `Document`; only `src` published.
- [x] Before publishing: a README (its example runs with the doc
  tests), the license texts (MIT and Apache), `repository`,
  `documentation`, keywords and categories in Cargo.toml.
- [x] `line(n)`: a line's text without its `\n` and the `\r` of a
  `\r\n`, borrowed (`Cow`) when it lies in one piece.
- [x] `edit_with`: an edit computed for each region (paste with several
  cursors, case, surround, comments); each region selects its new
  text; `PieceTree::text_in` for reading a region without a copy
  ([commands](docs/design/commands.md#an-edit-for-each-region-edit_with)).

## Later

- [x] Telling the editor what changed: a versioned change log
  (`version`, `changes_since`), and selections owned by the caller,
  tracked through it, one kind of them
  ([ADR 18](docs/adr/0018-a-change-log-instead-of-callbacks.md),
  [22](docs/adr/0022-caller-owned-selections.md),
  [23](docs/adr/0023-a-selection-is-a-set-of-regions.md)).
- [ ] What `run` returns besides whether the text changed (whether the
  command had an effect: vim macros stop when `fw` finds nothing).
- [ ] More command vocabulary, sketched in the first design of
  `docs/design/commands.md` (see its git history):
  - patterns: strings (`"fn "`, via a `Scanner::starts_with`), sets of
    chars (`['(', '[', '{']`), a run of one class (`Same(class_of)`),
    `Regex` (regex-automata reads chunk by chunk);
  - motion limits: `.within(Line)` (vim `f` stays on the line),
    `.or_end()` for char rules (a failed rule goes to the edge instead;
    built for `Up`/`Down`);
  - targets: `Offset(n)`, `Point { line, column }`;
  - selection ops: `flip`, `keep_primary`, `select_all`, `keep(…)`
    (helix `K`), `split_lines`, `add_cursor_below`;
  - edit ops: `insert_at(side, s)`, `wrap(a, b)`, several edits in one
    region (`edits_with`);
  - repeating a whole command, edits included (vim `3dw`, `3dd`);
  - the escape hatch, after `edit_with`: a closure form of the other
    ops (`motion(|s| …)`, `select_with`, `over_with`), with `Scanner`
    line methods for them;
  - a dry run, `preview(cmd) -> Regions`, to show where a motion
    would go.
- [ ] The engine: one scanner for all regions, seeking forward from
  the previous one instead of from the root.
- [ ] `presets`: a CUA command set built on the public API, a word
  definition, `TypingGroups` (the word-boundary undo rule).
- [ ] Columns in UTF-16 and chars, and changes as lines and columns for
  LSP and tree-sitter ([sketch](docs/design/sketch-columns.md)).
- [ ] Display cells (tab width, wide chars) for the goal column,
  computed by scanning one line, like the columns above (node metrics,
  if columns on huge lines must ever be fast).
- [ ] Graphemes: a unit for motions, behind a cargo feature.
- [ ] Views: per-view selections over a shared text and history
  ([document](docs/design/document.md)).
- [ ] Real snapshots ([ADR 9](docs/adr/0009-keep-arc-nodes-before-snapshots.md)).
- [ ] Compaction policy and leaf compaction; mmap or chunked loading
  of big files; a cap on add-buffer size (a huge `String` copies all of
  itself when it reallocates).
- [ ] Undo tree (perhaps whole tree versions, once snapshots exist);
  anchors (bookmarks, diagnostics, marks); search.
- [ ] Commands as data (config files), interpreted.
- [ ] Lookup caching: combined walks, a piece cache with a generation
  counter, a newline block index; after measuring on edited documents
  ([lookup caching](docs/benchmarks.md#lookup-caching-ideas-2026-12-28-measure-first)).
- [ ] A piece-based inverse, if copying deleted text into undo steps
  costs too much on huge deletes ([ADR 7](docs/adr/0007-inverse-computed-before-applying.md)).
- [ ] Performance: the gap to crop, a 10 MB file, memory use, tests at
  the release node width
  ([open performance work](docs/benchmarks.md#open-performance-work)).
