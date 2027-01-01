# Benchmarks (`benches/`)

Two benchmark files share one interface, `benches/common`'s `Doc`
trait, implemented for the table, the tree, `ropey` and `crop`, so
every workload runs on all four (`insert/tree/1000`,
`insert/crop/1000`...). A check before the benchmarks makes sure all
four end with the same text and line numbers.

- `benches/text.rs`: synthetic workloads. A seeded xorshift `Rng`, a
  1 MiB document cut up by scattered inserts (`fragmented(edits)`,
  about 2 pieces per edit in a piece structure; a rope doesn't
  fragment), and 100 fixed random offsets instead of one position
  (one position is a sample of one, kept warm in the cache).
- `benches/document.rs`: commands through `Document` (typing a word
  and undoing it, typing and undoing a char, up/down, left/right,
  Home/End) with 1 to 1000 cursors, one per line. Every workload keeps
  a steady state (one undo step, or there and back again), so
  iterations are alike and history doesn't grow.
- `benches/traces.rs`: real editing sessions replayed keystroke by
  keystroke from an empty document, the traces published rope
  benchmarks use (`benches/traces/`, ASCII-only variants from
  josephg/editing-traces, CC BY 4.0, attribution in its README).
  Each replay is checked once against the recorded final text.

## Results (laptop, December 2026)

Editing traces, whole replay:

| trace | edits | table | tree | ropey | crop |
|---|---|---|---|---|---|
| automerge-paper | 259,778 | 314 ms | 30.0 ms | 36.3 ms | 15.8 ms |
| seph-blog1 | 137,993 | 169 ms | 15.6 ms | 20.0 ms | 9.0 ms |
| rustcode | 40,173 | 18.0 ms | 5.9 ms | 7.3 ms | 3.7 ms |
| sveltecomponent | 19,749 | 5.5 ms | 2.6 ms | 3.1 ms | 1.1 ms |
| friendsforever | 26,078 | 15.6 ms | 2.7 ms | 3.4 ms | 1.0 ms |
| clownschool | 23,182 | 21.6 ms | 2.5 ms | 3.1 ms | 0.96 ms |

The tree takes about 115 ns per edit, crop about 60, ropey 140. (The
tree started at 40.3 ms on automerge-paper, see "Profiling".)

Synthetic workloads, measured before profiling (the tree's edits are
now about 25% faster, loading 27%):

| | table | tree | ropey | crop |
|---|---|---|---|---|
| load 1 MiB (now) | 200 µs | 199 µs | 408 µs | 149 µs |
| 100 insert + delete, 200k pieces | 43.7 ms | 32 µs | 33 µs | 16 µs |
| 100 line lookups, 200k pieces | 190 ms | 17.6 µs | 11.1 µs | 9.4 µs |
| keystroke + backspace, 100 cursors | 6.8 ms | 45 µs | 53 µs | 29 µs |
| keystroke + backspace, 1000 cursors | 71 ms | 1.05 ms | 0.68 ms | 0.57 ms |
| continuous typing, 1000 cursors | 24 ms | 0.38 ms | 0.50 ms | 0.52 ms |
| read everything, 200 pieces | 0.47 µs | 0.77 µs | 9.1 µs | 6.0 µs |
| read everything, 200k pieces | 0.49 ms | 1.75 ms | 16 µs | 14 µs |

What it says:

- Where the piece design was meant to win, it does: continuous typing
  with lanes, and reading a lightly edited document.
- Edits and lookups cost about 2× crop's. crop's leaves are 2 KB gap
  buffers in a shallow tree; ours hold 16 short pieces, so the tree
  is deeper and each edit touches more nodes.
- Reading a heavily edited document is ~100× slower than a rope,
  which never fragments, until `compact()` (see
  "Fragmentation").

## Document commands

Per command, P-core (`taskset -c 2`), 1 MiB document, cursors one per
line (`benches/document.rs`). Since 2026-12-28 benchmarks build with
`codegen-units = 1` (see "Command budget" below); the other tables in
this file were measured with the default 16 units, a few percent
slower.

| command | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| type a word (8 keys) + undo | 3.3 µs | 22.5 µs | 185 µs | 2.64 ms |
| type a char + undo | 326 ns | 2.9 µs | 28.9 µs | 410 µs |
| down + up | 380 ns | 3.7 µs | 38.3 µs | 384 µs |
| `go(Down)` + `go(Up)` | 252 ns | 2.5 µs | 24.6 µs | 244 µs |
| right + left | 105 ns | 454 ns | 3.8 µs | 38.3 µs |
| `go(Right)` + `go(Left)` | 102 ns | 465 ns | 3.9 µs | 40.6 µs |
| CUA arrows from parts (`when(is_cursor).otherwise(collapse(…))`) | 102 ns | 467 ns | 4.0 µs | 41.0 µs |
| Shift+right + Shift+left | 105 ns | 480 ns | 3.8 µs | 37.9 µs |
| `go(Right).extend()` + `go(Left).extend()` | 110 ns | 464 ns | 4.0 µs | 41.2 µs |
| End + Home | 182 ns | 2.0 µs | 20.1 µs | 202 µs |
| `go(LineEnd)` + `go(LineStart)` | 178 ns | 1.5 µs | 15.7 µs | 155 µs |

Before one codegen unit (16, the default): 3.7 µs, 370 ns, 397 ns,
119 ns and 203 ns at one cursor.

`go(Down)` + `go(Up)` is a third faster than the arrows: it reads the
column only when there is no goal yet, where `move_vertically` computes
it on every move (a line lookup and a walk along the line) and then
uses the goal instead. `go(LineEnd)` + `go(LineStart)` is a fifth faster than
End + Home at 1000 cursors: each looks up one line start, where
`move_line_end` and `move_line_start` take the whole line range (two).

About 0.3 µs per cursor per keystroke; a vertical move costs about as
much as a keystroke. Not because of `chunks_in`: checking its start in
the walk that finds it (one walk less) measured no change. callgrind
shows `line_start` at 49% of the instructions, nearly all binary
searches: the benchmark's fresh document is one 1 MiB piece, so every
line lookup searches its 17 000 newline offsets, twice (`newlines_in`
looks up both ends), about 10 searches per cursor and move. Fixed
in part: `line_start` does one search (`Buffer::nth_newline_from`), the
document asks only for the line start when it needs a column, and the
walk to the goal column stops at the `\n` instead of looking up the line
end. About 4 searches are left per cursor and move (`line_of` needs two);
down + up went from 578 ns to 397 ns per cursor, End + Home from 224 to
203 ns.

**Grouping cost.** Merging a keystroke into the open undo step composes
the whole step again (`Transaction::merge`), copying all the text typed
in it: O(group) per keystroke, quadratic over a group. Fine for words
(8 keys: nothing to see), but a group that never closes gets slower:
13.8 µs per keystroke after 100 000 keys in one step, against 0.3 µs as
a step of its own. Fixed by bounding steps: the document closes them at
word boundaries and after `MAX_GROUP_EDITS` (100) edits; now about
0.6 µs per keystroke however long typing goes on.

**Lazy groups.** ADR 16 lets the caller join as long as it likes (a vim
insert session), so history now keeps an open group: a joined change is
pushed as its patch and inverse, and the group is composed once, when
the step is needed whole (a new step, undo, a save), in a balanced fold
(O(size · log parts), the same patch as composing in order). Measured on
`History` alone (`history_group`, one group of N keystrokes then undo,
per keystroke):

| keys in the group | composed at once | lazy |
|---|---|---|
| 100 | 0.32 µs | 0.35 µs |
| 1 000 | 0.38 µs | 0.48 µs |
| 10 000 | 0.48 µs | 0.49 µs |
| 100 000 | 2.29 µs | 0.55 µs |

Composing at once grows with the group (each key copies the step);
lazy stays flat. For short groups the open group costs a little: typing
a word with one cursor (`document_type_word/1`) went from 3.26 to
3.44 µs (+5%, about 22 ns a key: the parts' vector and the fold's), and
nothing measurable from 10 cursors up. `MAX_GROUP_EDITS` still bounds
groups in `Document` until commands decide them (`Step::Join`).

## Fragmentation and `compact()`

Real editing fragments a document heavily. Replaying the traces ends
with one piece per 5 to 40 bytes (typing extends pieces, but every
insert into existing text and every backspace away from the end of
the typed run splits one):

| trace | final size | pieces | bytes per piece |
|---|---|---|---|
| automerge-paper | 105 KB | 5,755 | 18 |
| seph-blog1 | 57 KB | 6,250 | 9 |
| rustcode | 65 KB | 2,419 | 27 |
| sveltecomponent | 18 KB | 450 | 41 |
| friendsforever | 21 KB | 3,046 | 7 |
| clownschool | 21 KB | 3,868 | 5.5 |

So the `fragmented` fixtures are not exaggerated: 1,000 random edits
leave ~500 bytes per piece, better than any trace. Costs: reading
hands out thousands of tiny chunks, pieces take more memory than the
text (24 bytes each: 138 KB of pieces for automerge-paper's 105 KB),
the tree gets deeper, and the add buffers keep every byte ever typed.

`PieceTree::compact()` copies the text into one fresh buffer, as one
piece: reading is then ~25 ns however the document was edited (one
chunk), and the old buffers are freed. Measured (one-off program; a
criterion benchmark would rebuild a fragmented tree per iteration):

| document | read before | compact |
|---|---|---|
| automerge-paper | 26.5 µs | 0.25 ms |
| rustcode | 12.1 µs | 0.12 ms |
| 1 MiB, 1,000 edits | 22.6 µs | 0.85 ms |
| 1 MiB, 100,000 edits | 2.27 ms | 7.07 ms |

About 1 ms per MB, 5× a load; likely page faults on the fresh buffer
and freeing the old tree (not profiled). Fine at save time for usual
files; for very large files compact single fragmented leaves instead
(copy a leaf's small pieces into one), incrementally.

When to compact is the `document` layer's policy, not the tree's: on
save, when idle, or when bytes per piece drop below a threshold.

## Cursor scaling

Keystroke + backspace per cursor (20k pieces). Valgrind's cache
simulation (`--cache-sim=yes`, on a small harness that builds only
this fixture) showed constant instructions per cursor but L1 misses
rising, 76-84% of them in boundary checks: every check walks from the
root, and with many cursors the checks run in separate passes over all
cursors (`from_edits`, `check_patch`, then each edit checked again),
so each pass finds the leaves evicted again.

| change | 10 cursors | 100 | 1000 |
|---|---|---|---|
| before | 574 ns | 824 ns | 1376 ns |
| `apply` checks each boundary once (`check_patch`), edits skip it | ~510 | ~540 | ~1045 |
| `check_patch` remembers the leaf of the last end | ~494 | ~503 | ~1003 |

What is left, from 100 to 1000 cursors, is the L1 cache (`perf stat`
on a performance core): L1 misses go from 0.4 to 40 per cursor
keystroke and instructions per cycle from 3.96 to 2.03, while TLB and
last-level misses stay negligible. A keystroke at 1000 cursors touches
~1000 leaves, their lane buffers and the patch, far more than the
48 KB L1; every structure pays that (crop: ~576 ns per cursor).
Merging the remaining passes (checking inside the edit, no separate
check in `from_edits`) is the only lever left; not worth it for now.

## Profiling (valgrind's callgrind)

`debug = "line-tables-only"` in `[profile.bench]` keeps function and
line names in the optimized build. To count one replay exactly:

```sh
valgrind --tool=callgrind \
  --toggle-collect='traces::replay::<texere::text::tree::PieceTree>' \
  <traces bench binary> --bench --profile-time 1 automerge-paper/crop
callgrind_annotate --inclusive=yes callgrind.out.<pid>
```

(Selecting crop's benchmark while collecting only inside the tree's
`replay` counts the single correctness-check replay of the tree. The
binary path is printed by `cargo bench --no-run`; the demangled
function names by `nm -C`.)

Changes, automerge-paper (instructions per replay, time):

| change | instructions | time |
|---|---|---|
| start | 626.5M | 40.3 ms |
| `Piece::append`: an inserted piece's line breaks come from the append, no binary search | 544.5M | 33.6 ms |
| `cut` in place: a delete touches only the affected pieces | 506.7M | 30.2 ms |
| `memchr` for newlines in `Buffer::append` (load −27%) | 514.8M | 30.0 ms |

Tried and dropped:

- Checking char boundaries during the edit's own descent instead of a
  separate `locate` walk: −4% instructions, but time −2…−7% on short
  traces and +2% on automerge-paper. The checking walk visits the
  same nodes the edit visits next, so the edit finds them in cache:
  many instructions, little time.
- Counting a split piece's line breaks by scanning up to 64 bytes
  near its ends instead of binary searching: deletes −7%
  instructions, but net time ±2–4%.

Lessons:

- Instructions are not time. Removing mispredicted binary searches
  saved more time than instructions; removing a walk over cached
  nodes saved instructions but little time. Always time it too.
- rustc splits the crate into codegen units; inlining across them is
  weaker. An unrelated change can move a small hot function out of
  line (+2% on inserts once). `#[inline]` on small functions called
  from other modules makes that independent of the split.
- `#[inline(never)]` on helpers, in a profiling build only, shows
  costs that inlining otherwise hides in their callers.
- On this laptop, differences under ~3% are within noise and code
  layout effects; balanced power mode varies more than power saving.
- The CPU (Core Ultra 5 225H) has performance cores (0-3: 48 KB L1,
  3 MB L2), efficiency cores (4-11: 32 KB L1) and low-power cores
  (12-13), and the OS moves a benchmark between them. Pin runs to a
  performance core for stable numbers: `taskset -c 2 cargo bench ...`.
- `perf stat -e cycles,instructions,L1-dcache-load-misses,dTLB-load-misses,LLC-load-misses`
  (in the dev shell) reads the real counters; use the `cpu_core` lines.

### Scanner

`benches/text.rs`: `scan_chars` reads every char of the 1 MiB ASCII
document; `scanner_seek` makes a scanner at 100 random offsets. P-core
(`taskset -c 2`). First version, before tuning:

| 1 MiB, ASCII | 0 edits (one piece) | 1,000 edits | 100,000 edits |
|---|---|---|---|
| `str::chars` (the floor) | 460 µs (0.44 ns/char) | 462 µs | 680 µs |
| `chunks()` + `chars` | 460 µs | 483 µs | 4.66 ms |
| scanner forward | 5.06 ms (4.8 ns/char) | 4.69 ms | 10.66 ms |
| scanner backward | 4.60 ms | 4.37 ms | 10.57 ms |

Seeking (a scanner plus one `peek`): 64 ns at 100 edits, 73 at 1,000,
84 at 10,000, 99 at 100,000.

After tuning (the piece's text kept in the scanner, an ASCII fast path,
one descent per seek):

| 1 MiB, ASCII | 0 edits (one piece) | 1,000 edits | 100,000 edits |
|---|---|---|---|
| `str::chars` (the floor) | 460 µs | 463 µs | 679 µs |
| `chunks()` + `chars` | 460 µs | 482 µs | 4.61 ms |
| scanner forward | 648 µs (0.62 ns/char) | 683 µs | 4.61 ms |
| scanner backward | 748 µs (0.71 ns/char) | 784 µs | 5.06 ms |

Seeking: 74 ns at 100 edits, 81 at 1,000, 87 at 10,000, 97 at 100,000.

- Reading is 7.8× faster forward, 6.1× backward, within 1.4× of
  `str::chars` in one piece and level with `chunks()` + `chars` once the
  text is fragmented, where crossing pieces dominates.
- One descent per seek didn't make seeking faster: the second descent
  walked nodes the first had just brought into cache, so it was cheap;
  what's left is mostly the cache misses of the one descent. (It is a
  little slower in small trees, 64 → 74 ns at 100 edits, for reasons
  not yet found.)

- About 4.4 ns per char of overhead in every document, as the one-piece
  document shows (no piece to cross): each char looks the piece up
  twice and slices three times (`walk.piece()`, `piece_text`, `[inner..]`)
  before decoding one byte. `chunks()` + `chars` does that once per
  piece. Fixed, see "After tuning" above.
- Crossing pieces costs about what the forward walk does (20–28 ns per
  piece at 100,000 edits, cache misses on scattered leaves): `Walk` is
  fine.
- A seek is two descents (`check_position`, then `walk`); checking the
  char boundary in the walk's own descent would make it one.

### Command budget: `go(Right)`/`go(Left)` against the arrows

(The hand-written commands, `document_left_right` and the other
references below, were removed with the old commands; their numbers
here are the record of the budget.)

`benches/document.rs`, `document_go_left_right` next to
`document_left_right`: right and left again at every cursor, 1 MiB
fresh document, P-core. The budget is within 10% of the arrows.

| per cursor | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| `move_right` + `move_left` | 124 ns | 49 ns | 42 ns | 40 ns |
| `run(go(Right))` + `run(go(Left))` | 261 ns | 197 ns | 189 ns | 191 ns |
| the same, `DEPTH` 4 (an experiment) | 187 ns | 119 ns | 112 ns | 111 ns |

Over budget, 4.8× at 1000 cursors. callgrind (1000 cursors, 300 rounds):
the arrows run 122 M instructions, the motions 330 M, of which 191 M
(58%) are `memcpy` inside `PieceTree::scanner`. Without it the motions
are at 139 M. The walk's path, an `ArrayVec` of 32 entries of 24 bytes
(about 780 bytes), is copied whole each time the walk or the scanner
moves (out of `walk`, into `Scanner`, into the `Result`), unused
entries included. The scanning itself costs about what the arrows do.

After the fix (`Walk` keeps no path, 48 bytes, and seeks again from the
root at a leaf's edge; `scanner`, `walk` and `seek` marked `#[inline]`,
since motions are generic and compiled in the caller's crate):

| per cursor | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| `move_right` + `move_left` | 110 ns | 48 ns | 40 ns | 39 ns |
| `run(go(Right))` + `run(go(Left))`, no path | 188 ns | 121 ns | 113 ns | 110 ns |
| the same, the seek path `#[inline]` | 135 ns | 70 ns | 63 ns | 61 ns |

- Without the path the instructions were close (150 M against 121 M),
  cache misses and mispredicted branches the same, but 14 M more
  stores: the scanner came back from a call in texere through memory.
  Inlined, it lives in registers.
- Still 1.6× over the arrows in this benchmark, while a plain binary
  doing the same loop measures 41 against 38 ns. Marking `piece_text`
  `#[inline]` as well made it worse (88 ns): the loop is sensitive to
  how code is laid out across crates. Not explained yet.

Reading and seeking after the fix (`benches/text.rs`):

| 1 MiB, ASCII | 0 edits | 1,000 edits | 100,000 edits |
|---|---|---|---|
| scanner forward | 587 µs | 600 µs | 5.45 ms |
| scanner backward | 643 µs | 679 µs | 6.37 ms |

Seeking: 18 ns at 100 edits, 27 at 1,000, 37 at 10,000, 48 at 100,000
(74 to 97 ns with the path). Fragmented reading pays for the seek per
leaf: 5.45 ms forward against 4.61 ms with the path (and for
`chunks()` + `chars`), 6.37 ms back against 5.06.

Where the remaining 1.6× comes from (the budget pair, 1000 cursors):

| build | `move_*` | `go(…)` | ratio |
|---|---|---|---|
| default (`bench` profile, 16 codegen units) | 39.2 ns | 61.2 ns | 1.56× |
| `lto = "fat"` + `codegen-units = 1` | 34.7 ns | 40.1 ns | 1.15× |
| `codegen-units = 1` only | 37.1 ns | 43.6 ns | 1.17× |

- Mostly how the caller's crate is cut into codegen units, not the
  crate boundary: a generic, non-`#[inline]` function is built once per
  crate in one unit, and callers in other units call it instead of
  inlining it. The arrows don't meet this: their code all sits in
  texere's own units.
- The cliff between 61 and 88 ns was `PieceTree::scanner` falling out
  of `Go::apply`: inlining `find_entry` (or `piece_text`) made
  `scanner` bigger and LLVM dropped the `#[inline]` hint. Now
  `#[inline(always)]` on `scanner` and `walk`; more hints
  (`find_entry`, `len`, `Selection::cursor`) gained nothing.
- An editor built with LTO, as release builds of applications often
  are, gets within 15%. Without it, closing the rest means fewer calls
  per cursor in the caller's crate (the transform closure, `apply`).

Within budget after `#[inline]` on `Go::apply`, `Go::run` and
`SelectionSet::transform`, so the per-cursor closure, the motion and the
scanner are compiled together in whichever unit runs the command (two
runs, default build):

| per cursor | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| `move_right` + `move_left` | 120 ns | 49 ns | 40 ns | 39.7 ns |
| `run(go(Right))` + `run(go(Left))` | 119 ns | 50 ns | 42 ns | 43.4 ns |
| | −1% | +1% | +3% | +9.4% |

The other document benchmarks didn't move (`transform` is theirs too):
a char + undo 385 ns, ↓↑ 400 ns, End/Home 203 ns at one cursor.

Shift+arrows (`document_shift_left_right` against
`document_go_shift_left_right`, `.extend()`), and a warning about
measuring in 16 codegen units. At 1000 cursors:

| build, groups in the binary | arrows | `go(…)` | Shift | `go(…).extend()` |
|---|---|---|---|---|
| default, all four groups | 39.4 ns | 46.0 ns (+17%) | 39.6 ns | 47.3 ns (+19%) |
| default, only the plain pair | 39.6 ns | 43.6 ns (+10%) | | |
| default, only the Shift pair | | | 39.6 ns | 43.3 ns (+9%) |
| `codegen-units = 1`, all four | 37.2 ns | 41.0 ns (+10%) | 37.4 ns | 41.2 ns (+10%) |

The same motion code measures 43.6 or 46.0 ns depending on which other
functions the benchmark binary holds: they change how the crate is cut
into codegen units, and so what gets inlined. With one unit the numbers
are steady and the actions are at the budget's edge.

**Now measured with `codegen-units = 1`** (`[profile.bench]`), the whole
document benchmark in one binary. At 1000 cursors: `go(…)` 40.6 ns
against 38.3 (+6.2%), `.extend()` 41.2 against 37.9 (+8.5%); within
the budget at every cursor count.

**A regression, and the rule it taught.** The vertical motions
(`ea3569a`) made `go(Left)`/`go(Right)` slower, 40.7 → 47.8 ns per
cursor, with no new work for them: `Travel::travel` stopped being
inlined and returned its result through memory. Forcing it inline made
`Go::apply` fall out instead (62 ns). With `#[inline(always)]` on the
whole per-cursor path (`PieceTree::scanner`, `walk`, `Travel::travel`,
`Go::apply`) only the loop is left, and the motions are back within
budget: 40.7 ns against 37.8 (+8%), the CUA arrows from parts 41.0
(+9%). The rule: on the per-cursor path, `#[inline]` is not enough;
each level that grows pushes the one above it out.

### Edit ops: `run(insert("a"))` against `paste("a")`

Pasting "a" at every cursor and undoing it, against the same through
the command API (`document_paste_undo`, `document_run_insert_undo`;
`paste`, not `insert`, since both make a step of their own):

| cursors | `paste` | `run(insert)` | |
|---|---|---|---|
| 1 | 333 ns | 352 ns | +5.7% |
| 10 | 2.96 µs | 2.99 µs | +0.9% |
| 100 | 28.9 µs | 29.7 µs | +2.9% |
| 1000 | 409 µs | 418 µs | +2.3% |

Within budget: the work is the same (`Document::change` moved into the
engine), with the step carried in `Run`. The motions didn't move with
`Run`'s text now `&mut`: `go(Right)`/`go(Left)` 40.9 ns, the arrows 37.6.

After `then` (`edit_each` stopped cloning: the starting selections are
moved into the step, and its "after" set once when the command ends),
`run(insert)` is +0.5%, +2.7%, +2.5%, +1.3%.

### `then`: Backspace from parts against `delete_backward`

`go(Left).extend().when(is_cursor).then(delete())` and undo, against
`delete_backward` and undo (`document_go_backspace_undo`,
`document_backspace_undo`):

| cursors | `delete_backward` | from parts | |
|---|---|---|---|
| 1 | 402 ns | 466 ns | **+16%** |
| 10 | 3.63 µs | 3.97 µs | +9.3% |
| 100 | 38.5 µs | 41.8 µs | +8.5% |
| 1000 | 676 µs | 731 µs | +8.2% |

Within budget from 10 cursors; over with one. The motions alone are
not slower with one cursor (`go_left_right/1` 100 ns against 104): the
excess, about 64 ns, is the extra pass "select, then act" makes, about
50 ns of fixed cost with one cursor (a new `SelectionSet`, allocated
and normalized), where `delete_backward` builds its edits straight from
the cursors. Open: a `SelectionSet` holding one selection inline would
take the allocation out of every pass.

### `Step::Join`: a word joined through the command API

`run(insert(…))` for the first letter, `.step(Step::Join)` for the seven
others, then undo, against `doc.insert` eight times and undo
(`document_join_word`, `document_type_word`): +2.3%, +6.2%, +2.2%,
+2.8% for 1, 10, 100, 1000 cursors. Within budget.

### The change log (2026-12-30)

Every `run`, `undo` and `redo` now also logs its patch (ADR 18).
Against the commit before, pinned, two rounds each:

| | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| insert + undo, patch cloned for the caller too | +28% | | +2% | |
| insert + undo, patch borrowed from the log | +12% (351 → 392 ns) | +2% | +1% | 0 |
| Backspace + undo, borrowed | +8% (444 → 480 ns) | 0 | 0 | 0 |
| a joined word, borrowed | +8% (3.66 → 3.95 µs) | +3% | +1% | −1% |

What remains is keeping 4 MiB of patches: each push allocates fresh
memory and frees a cold, old patch, where returning the patch freed it
while it was still warm.

### Checking a plain selection value (2026-12-30)

What `run` would pay to check caller-owned selections it can't trust
(ADR 22: every selection in the text and on a char boundary), against
`go(Right)` + `go(Left)` (two runs) on the same document. A temporary
benchmark, removed after measuring; two rounds agreed within 3%.

| document | | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|---|
| fresh (1 piece) | check | 4.4 ns | 40 ns | 0.41 µs | 4.6 µs |
| | → right, ← left | 102 ns | 475 ns | 4.2 µs | 42.6 µs |
| | check per run | **+9%** | **+17%** | **+20%** | **+21%** |
| fragmented (20 001 pieces) | check | 8.7 ns | 0.20 µs | 2.0 µs | 19.9 µs |
| | → right, ← left | 108 ns | 925 ns | 10.4 µs | 133 µs |
| | check per run | **+16%** | **+43%** | **+39%** | **+30%** |

One `is_char_boundary` per cursor is a descent of the tree, about as
dear as the cheapest motion's own seek; on a fragmented tree each one
misses the cache. Over the 10% budget everywhere but one cursor on a
fresh text, so plain values are not checked on every run.

### The same commands in a mixed program (2026-12-31)

`benches/mixed.rs` runs the commands of `document.rs` in a program
that also runs them through `&dyn Command` and on one tracked
`Selection`. A command's speed should not depend on what else the
program does; where it does, it rests on the compiler inlining a
function that has one caller. At step 6 of caller-owned selections
(`d035f6a`), against `document.rs`, two rounds each:

| | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| → right, ← left | +7% | +7% | +6% | +5% |
| CUA arrows | +5% | +7% | +7% | +3% |
| down, up | +2% | +2% | +2% | +2% |
| insert + undo | 0 | −1% | −2% | −1% |
| Backspace + undo | +6% | −1% | −1% | 0 |

Through `&dyn Command` it is the same as statically, within 2%. The
cheapest motions lose 5–7% in the mixed program; edits nothing. A
single tracked `Selection` costs 130 ns for → and ←, a set of one 100:
it runs as a set built for the run.

A first try at a path of its own for one `Selection` (a second branch
in the engine, `Document::run` generic over the target) made it 77 ns,
but the same commands on sets 50–60% slower in a program that used
both (the CUA arrows at 10 to 1000 cursors, → and ← at one): the op
functions had two callers and were no longer inlined. Left unbuilt;
hence one kind of selection, cheap for one region (ADR 23).

### The loop as a boundary (2026-12-31)

After ADR 23 (one kind of selection, `c115a7e`) the mixed program still
cost → ← and the CUA arrows 5–7%. Two experiments, two rounds each:

- the mixed program without `&dyn Command`: equal to `document.rs`
  within 1.5% for those, so the `dyn` use was the cause (a vtable needs
  each command's `run` as a function of its own, and the static path
  stops inlining it too); but ↓ ↑ ran 11% *faster* there than in
  `document.rs`, whose other commands slowed it: no binary was a clean
  baseline;
- `document.rs` with its calls through the mixed program's helper:
  within 2.5%, so the helper was not the cause.

The fix: the loop of every op (`run_each`, `edit_each`) is
`#[inline(never)]`, one compiled function per op that a static call and
a `dyn` call both reach, and into which the op's nest, called only
there, inlines. Since then each command costs the same alone, in the
mixed program statically, through `dyn`, and in the mixed program
without `dyn`: within ±3% (Backspace −4% through `dyn`). Against
before, through `dyn`, as a keymap runs commands: ↓ ↑, edits and the
CUA arrows within ±3%, → ← +6% at 1000 cursors and within 3% below.
Against the fastest case before (each command alone): → ← +7–11%, the
CUA arrows +4–8%, the rest within 2%; that case was what the program
around it allowed, never what an editor got.

**The baseline from here**, per call pair, alone (through `dyn`):

| | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| → right, ← left | 103 ns (106) | 475 ns (479) | 4.2 µs (4.2) | 42.7 µs (43.2) |
| CUA arrows | 103 ns (106) | 476 ns (479) | 4.2 µs (4.2) | 41.9 µs (41.9) |
| ↓ down, ↑ up | 252 ns (259) | 2.5 µs (2.5) | 24.5 µs (24.8) | 243 µs (242) |
| insert + undo | 390 ns (388) | 3.0 µs (3.0) | 29.6 µs (29.4) | 418 µs (419) |
| Backspace + undo | 507 ns (489) | 4.1 µs (4.1) | 41.3 µs (41.2) | 736 µs (727) |

The rule: a change keeps `document.rs` and `mixed.rs` (static and
`dyn`) within ±3% of each other.

### One region inline, regions changed in place (2026-12-31)

ADR 23's step 11: a selection of one region keeps it inline
(`Regions::One`), and `transform` clones the selection (free for one
region, one exact allocation for more), changes every region in place
in one plain loop and merges only if they are out of order or collide.
Before, every motion collected into two vectors, sorted and collected
again, one region or a thousand.

Two attempts on the way, measured and dropped: a `One` branch calling
the op on its own, besides the loop, made 10 cursors and up 42–63%
slower; one loop with the size tested inside it, 4–17% slower. Either
way the op had two call sites (the second time once the compiler split
the loop), and inlined into one only: the rule behind "The loop as a
boundary" holds inside the loop too.

Two rounds each, against `afaa097`, alone (mixed and `dyn` within 3%,
but → ← through `dyn` at 1 cursor +4%, 2.5 ns):

| | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| → right, ← left | 58 ns (−43%) | 220 ns (−53%) | 1.9 µs (−53%) | 18.9 µs (−55%) |
| CUA arrows | 58 ns (−44%) | 213 ns (−55%) | 1.9 µs (−52%) | 18.1 µs (−56%) |
| ↓ down, ↑ up | 207 ns (−18%) | 2.2 µs (−12%) | 22.2 µs (−9%) | 222 µs (−7%) |
| insert + undo | 351 ns (−12%) | 3.1 µs (+1%) | 29.5 µs (0%) | 418 µs (+1%) |
| Backspace + undo | 411 ns (−20%) | 4.0 µs (−2%) | 40.3 µs (−2%) | 713 µs (−2%) |

This is the baseline from here. Edits at 10 cursors and up are
unchanged: their cost is the patch and the text, and `map` still
collects (step 12).

### Everything in place (2027-01-01)

ADR 23's step 12, in two commits, each measured against the one before:

- **Ops change the selection in place.** The engine copies it first
  only when an edit follows an op in the same command (Backspace:
  extend left, then delete), the one case where undo needs it. `Then`
  asks its second part (`Command::edits`) inside the concrete type, so
  the answer is a constant; asked once per command in `Document::run`
  instead, a virtual call through `dyn`, it cost 10 ns a command (49 ns
  against 28 static, one cursor). Motions: −51% for one cursor, −16%
  for ten, −7–10% for 100–1000; ↓ ↑ −1–6%.
- **Edits map the selection in place.** In a selection the starts and
  ends in order ascend, so one walk over the patch maps them all, each
  with its own `Assoc` (`Patch::map_sorted`); the engine copies the
  selection only for a command's first change. One region keeps a
  path of its own: through the general walk it cost 13 ns more.
  Edits: −2–10% at every size. `typing/tree` (text.rs), which calls
  `map_positions` on that walk: within 1% from 100 cursors, +3% and
  +5% at 1 and 10, the edge of that benchmark's noise.

**The rule, made precise.** At 28 ns a command pair, 3% is under 1 ns,
less than the one indirect call a `dyn` command costs. So: a change
keeps `document.rs` and `mixed.rs` (static and `dyn`) within 3% of each
other, **or within 2 ns per command, whichever is larger**: the price
of dynamic dispatch, nothing more. Through `dyn`, motions at one
cursor cost 1.6 ns a command more (31.2 ns a pair against 28.0). One
row breaks the rule, before step 12 as after: Backspace + undo at one
cursor in the mixed program settles at ~400 or ~440 ns from one build
to the next (386 alone).

**The baseline from here**, per call pair, alone (through `dyn`):

| | 1 cursor | 10 | 100 | 1000 |
|---|---|---|---|---|
| → right, ← left | 28.7 ns (32.6) | 188 ns (189) | 1.78 µs (1.79) | 17.5 µs (17.0) |
| CUA arrows | 28.0 ns (31.2) | 178 ns (180) | 1.67 µs (1.68) | 16.8 µs (17.0) |
| ↓ down, ↑ up | 196 ns (199) | 2.14 µs (2.12) | 21.8 µs (21.6) | 216 µs (216) |
| insert + undo | 337 ns (337) | 2.89 µs (2.84) | 28.3 µs (28.3) | 403 µs (406) |
| Backspace + undo | 386 ns (394) | 3.58 µs (3.55) | 38.2 µs (38.2) | 694 µs (692) |

Against the baseline of "The loop as a boundary", before ADR 23's
steps 11–12: → ← 3.6× faster at one cursor and 2.4× at 1000, the CUA
arrows 3.7× and 2.5×, ↓ ↑ 11–22% faster, edits 4–24% (Backspace at one cursor 507 → 386 ns).

### `edit_with`: an edit from a closure (2027-01-01)

The same edit as `insert("a")` made by `edit_with(|_| Some("a"))`
(`document_edit_with_insert_undo`), and paste with one 10-byte
`String` line per cursor, cloned into the patch
(`document_edit_with_paste_undo`), each with its undo, against
`document_run_insert_undo` in the same run (two rounds, medians
averaged):

| cursors | `insert` | `edit_with`, same edit | | paste | |
|---|---|---|---|---|---|
| 1 | 396 ns | 388 ns | −2.1% | 402 ns | +1.5% |
| 10 | 2.88 µs | 2.83 µs | −1.5% | 3.24 µs | +12.7% |
| 100 | 28.1 µs | 27.8 µs | −0.9% | 29.8 µs | +6.0% |
| 1000 | 402 µs | 397 µs | −1.2% | 422 µs | +5.0% |

The closure, the `Site` and the recorded lengths cost nothing to
measure, and placing the regions on their new text in one pass
(`Regions::place_replaced`, O(regions)) is a little cheaper than
mapping them through the patch, as `insert` does. Paste pays for its
content: 10 bytes where `insert` has 1, and a `String` cloned per
cursor and dropped by the undo, about 15 to 40 ns a cursor.

Adding the `Site` and then the placement to `edit_each` left typing,
Backspace and word typing within noise at 1 to 1000 cursors, both
times against a base checkout. (`insert` at 1 cursor is the bimodal row
again: 396 ns here, 335 ns in those runs.)

### The change log keeps deleted text (2027-01-01)

For changes described in lines and columns (LSP, tree-sitter), the
log must know what each patch deleted. Three ways, each against the
commit before (`document_*` rows, one cursor; 10 to 1000 cursors
stayed within about ±2% for all three):

| the log keeps | insert + undo | Backspace + undo |
|---|---|---|
| the inverse, cloned | +60 ns (+16%) | +54 ns (+14%) |
| the inverse, shared with history (`Arc`) | +51 ns (+14%) | +60 ns (+16%) |
| the deleted text only (kept) | +40 ns (+10%) | +3% (bimodal) |

Sharing ran 9% *fewer* instructions (callgrind) and was no faster:
each `Arc` clone and drop is an atomic read-modify-write, about 20
cycles, and a change made about eight of them. A cost fixed per change
shows at one cursor and vanishes at many, where copying grows with the
patch; callgrind counts the atomic as one instruction. Keeping the
first version's `Transaction::new` out of line (callgrind's model
blamed mispredicted jump tables there) changed nothing measured.

The deleted text is the inverse's text, and all the log needs: copying
an empty `String` allocates nothing, so typing pays nothing (a word
of eight keys and an undo: +3.5%, one slow round of four); what
remains is one small allocation where text was deleted, the undo of
typing included.

## Open performance work

- **Compaction policy and leaf compaction**: `compact()` exists (see
  above); when to call it belongs to the `document` layer. For very
  large files, compact single fragmented leaves incrementally. Reading
  a fragmented tree without compacting is still ~9 ns per piece (the
  table ~2.5 ns): leaves are scattered in memory.
- **The structural gap to crop** (~2× on edits): larger leaves, or a
  cached last-edit position (a "finger") so local edits skip the
  descent. A design discussion, not a micro-optimization.
- **The tests cover width 4 only.** At 16 the proptests pass, but
  their documents are too small for deep trees, and the unit tests
  assume width-4 shapes. Consider a cfg flag for larger random
  documents at the release width.
- **Table: boundary checks cost more than the edit.** Not worth
  fixing if the table stays only as a test model.
- Still to measure: a 10 MB file, memory use (counting allocator).

### Lookup caching (ideas, 2026-12-28; measure first)

Every lookup starts at the root and keeps no state between calls; the
only reuse is `check_patch`'s remembered leaf (1376 → ~1003 ns per
cursor at 1000 cursors, so locality is real). Ideas, cheapest first:

1. **Combined walks**, no state: `offset_to_point` and `point_to_offset`
   take 3 descents where one walk could collect bytes and line breaks
   together; `chunks_in` and `delete` check a range with 2 descents
   before their own; `find_entry` could return the other metric's
   prefix sum instead of a second pass over the children.
2. **A piece cache**: remember `{ generation, range, lines_before,
   piece }` for recently located pieces; an offset inside `range`, or a
   line inside the piece's lines, needs no descent (VS Code's search
   cache and last-visited-line cache).
   - Invalidation by a **generation counter** bumped in every mutation
     path: correct by construction, ~10 lines. Shifting ranges instead
     of dropping them is hard (pieces extended in place, rebalancing)
     and not worth it before the simple form is measured.
   - In `&self` lookups it needs `Cell` (a `Copy` entry, no `RefCell`),
     which makes `PieceTree` `!Sync`: a snapshot can still be moved to
     another thread (`Send`), not shared by reference. Record it as an
     ADR if chosen. The alternative is a finger the caller holds
     (close to the planned `Scanner`), `Sync` and one per cursor.
   - Pieces are too small in edited text (5–40 bytes, shorter than a
     line) for many hits; a **leaf** cache hits more, but must not hold
     an `Arc<Node>` clone: the count of 2 would make every edit's
     `make_mut` copy the leaf. Store an index path or a generation-
     guarded pointer instead.
   - Needs a property test that **interleaves** lookups and edits; the
     current tests mostly edit, then look up, and would miss a stale
     entry.
3. **A newline block index for big pieces**: in a freshly loaded file
   (one piece) a cache saves nothing; the cost is the binary search
   through 136 KB of newline offsets (49% of up/down). Counts per block
   would keep the searches short and in cache.
4. **Prefix sums per node** to binary-search 16 entries: probably no
   faster than the linear scan; only if a profile shows `find_entry`.

Before any of it: a fragmented-document variant of the movement
benchmarks in `benches/document.rs` (all `document_*` numbers use a
fresh file), and a callgrind profile of how much is descent.
