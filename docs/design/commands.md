# Commands

How editors describe what to do with the text and the selections, and
how texere runs it. **Designed, not implemented yet:** the code here
shows the shape of the API, not working Rust.

Decisions: [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md) mechanism vs policy,
[14](../adr/0014-commands-are-descriptions-run-in-one-pass.md) commands as descriptions,
[15](../adr/0015-command-vocabulary.md) vocabulary,
[16](../adr/0016-the-caller-decides-undo-steps.md) undo steps,
[17](../adr/0017-runtime-commands-dynamic-outside-static-inside.md) runtime commands,
[18](../adr/0018-a-change-log-instead-of-callbacks.md) change log (proposed),
[19](../adr/0019-conditions-and-repetition.md) conditions and repetition.

## The principle: mechanism in texere, policy in the editor

texere gives what every editor needs, done well and fast. Each editor
decides what its keys *mean*.

| mechanism (texere) | policy (the editor, or an optional preset) |
|---|---|
| text storage, patches, line lookups | what a "word" is |
| reading chars both ways from an offset | which motions exist (`w`, Ctrl+→, `%`, `f<c>`) |
| selections: mapping through edits, merging | what a cursor *is* (a caret, a vim block, a helix 1-char selection) |
| undo steps, merging, saved marker, size limit | **which edits make one undo step** |
| a way to *describe* commands and run them fast | the keymap |

Test for "is it texere's job?": would two editors want it to work
differently? If so, texere offers the building blocks (and maybe a
default), never the only version.

## Layers

```text
                ┌──────────────────────────────────────────────────┐
  the editor    │ keymap: Key → Command      (vim / helix / CUA)   │
                └───────────────────────┬──────────────────────────┘
                                        │ doc.run(command)
  ┌─────────────────────────────────────▼────────────────────────────┐
  │ document    Document: text + selections + history; run, undo,    │
  │             redo, save marker. The one place that changes state. │
  ├──────────────────────────────────────────────────────────────────┤
  │ command     the builders (go, insert, delete, …), modifiers      │
  │   (new)     (when, otherwise, fallback, times), then, and the    │
  │             engine that runs a command over every selection      │
  ├────────────────────┬──────────────────────┬──────────────────────┤
  │ selection          │ history              │ text                 │
  │ Selection,         │ Transaction, History │ PieceTree,           │
  │ SelectionSet,      │ + Step::New/Join     │ + Scanner, Pattern   │
  │ map, merge         │ + lazy groups        │   (new)              │
  ├────────────────────┴──────────────────────┴──────────────────────┤
  │ change      Patch, Edit: the currency between all layers         │
  └──────────────────────────────────────────────────────────────────┘
  presets (optional, later): basic/CUA commands, a word definition,
  TypingGroups (the word-boundary undo rule), built only on public API
```

New: `text::Scanner` and patterns, the `command` module, `Step` and
lazy groups in history, and later `presets` (today's `move_*` and
`delete_*`, moved out of `Document`). Unchanged: `change`, the piece
tree, `Selection`/`SelectionSet`, the history machinery.

## The base: `Scanner` (text layer)

**Built** (`src/text/tree/scanner.rs`): `offset`, `next` (as an
`Iterator`), `prev`, `peek`, `peek_back`. `starts_with` and the line
methods below come when motions need them.

A position in the text that reads chars in both directions. Seeking
costs O(log n) once; after that each char is O(1): inside a chunk it's
a pointer bump, crossing to another piece in the same leaf is O(1),
and to another leaf a seek from the root; nothing is allocated, and a
scanner is small (80 bytes), so making one per selection is cheap.

```rust
impl Scanner<'_> {
    fn offset(&self) -> usize;
    fn peek(&self) -> Option<char>;          fn peek_back(&self) -> Option<char>;
    fn next(&mut self) -> Option<char>;      fn prev(&mut self) -> Option<char>;
    fn starts_with(&self, s: &str) -> bool;  // lookahead across chunks
    fn line(&self) -> usize;                 fn line_start(&self) -> usize;  // …
    fn text(&self) -> &PieceTree;
}
```

Not "Cursor": in this API a cursor is the caret (`Selection::cursor`,
`add_cursor`). Most code never names `Scanner`; only hand-written
motions ([the escape hatch](#the-escape-hatch-immediate-style)) see it.

**Patterns.** One trait, the way `str::find` takes a `Pattern`:

| pattern | matches |
|---|---|
| `'x'` | that char |
| `"fn "` | that string, starting here (via `starts_with`) |
| `['(', '[', '{']` | any of them |
| `char::is_whitespace`, any `Fn(char) -> bool` | where it returns true |
| `Same(class_of)` | a run of chars of one class (the class of the first one) |
| later: `Regex` | via `regex-automata`, which reads chunk by chunk |

## A command is a description, run in one pass

Like iterators: building a chain does nothing yet. `doc.run(cmd)`
consumes it, the way `collect()` consumes an iterator.

```text
iterator:  source       →  adapters (map, filter)  →  consumer (collect)
command:   selections   →  ops (motions, edits)    →  doc.run
```

A command is a sequence of **ops**, of two kinds:

| op | per selection, it… | the text |
|---|---|---|
| **selection op** | scans and returns a new selection | unchanged |
| **edit op** | returns an optional `Edit` (a range plus new text) | one `Patch` for all selections |

`then` joins ops. The engine runs them in order:

```text
for each op:
    selection op: for each selection: seek a Scanner, scan → new selection
                  then normalize (sort, merge)
    edit op:      for each selection: → Option<Edit>
                  → one Patch → apply to the text → map the selections
the patches of all edit ops → composed into ONE undo step
return an Outcome (its fields are open, see "Later")
```

So one `doc.run` is one undo step at most, however many ops it has.

## Terms and grammar

From small to large:

| term | what it is | input → output | examples |
|---|---|---|---|
| **Pattern** | what to look for, one char (or string) at a time | `char` → bool | `'x'`, `"fn "`, `char::is_whitespace`, `Same(class_of)` |
| **Rule** | one instruction that moves a scanner | position → position, or *fails* | `.by(n)`, `.over(p)`, `.until(p)`, `.through(p)` |
| **Motion** | where to go: a **start** (direction or target) plus rules in order, plus limits | position → position, or fails | `go(Right).over(blank).over(word)`, `go(LineEnd)` |
| **Action** | which end of the selection the motion moves, and what happens to the other end | (selection, motion) → selection | *move* (default), `.extend()`, `.select()`, `.on(Start)` |
| **Op** | one thing done to every selection | per selection: a new selection, or an edit | a motion with its action, `collapse(Start)`, `insert("x")`, `delete()` |
| **Modifier** | changes *when* or *how often* an op applies | op → op | `.when(guard)`, `.otherwise(op)`, `.fallback(op)`, `.times(n)` |
| **Command** | ops in order, joined by `.then`; what `doc.run` executes; at most one undo step | document → document | `go(Left).select().then(delete())` |

Supporting words:

- **Direction:** `Left`/`Right` in text order (in right-to-left text,
  `Right` still means "towards the end of the text"); `Up`/`Down` for
  lines.
- **Target:** a jump destination: `LineStart`, `LineEnd`, `TextStart`,
  `TextEnd`, `Offset(n)`, `Point { line, column }`.
- **Side:** an end of a selection. `Start`/`End` go by text order;
  `Head`/`Anchor` go by direction.
- **Guard:** a test on one selection: `is_cursor`, `is_selection`, any
  `Fn(&Selection) -> bool`.
- **Unit:** what one step is: `Char`, later `Grapheme`; `Line` for
  `Up`/`Down`, which keeps the goal column.

How they connect:

```text
Command      :=  Op ( .then(Op) )*  [ .step(New | Join) ]

Op           :=  ( SelectionOp | EditOp )  Modifier*
Modifier     :=  .when(Guard) [.otherwise(Op)]  |  .fallback(Op)  |  .times(n)

SelectionOp  :=  Motion [Action]                 -- no Action: it moves
              |  collapse(Side) | flip() | keep_primary() | …

Motion       :=  go(Direction) ( Rule | .repeat(n) )* [.within(Line)]
                                   -- no Rule at all: an implicit .by(1)
              |  go(Target)
Rule         :=  .by(n) | .over(Pattern) | .until(Pattern) | .through(Pattern)
Action       :=  .extend() | .select() | .on(Side)

EditOp       :=  insert(text) | delete() | wrap(a, b) | …
```

The semantics:

1. **A motion is already an op.** `go(Left)` can be run as it is;
   `.then` is only for chaining ops.
2. **Building order is fixed by the types:** first the motion (rules,
   limits, action, in any order among themselves), then modifiers,
   then `.then`. After `.when(…)` the value is an op, and `.over` no
   longer exists on it.
3. **A method applies to everything on its left**, as with iterators:
   `a.then(b).times(3)` is "(a, then b) three times". To scope a
   modifier to one op, put it in the argument: `a.then(b.times(3))`.
4. **Ops in a chain run in order; each sees the result of the one
   before**, the text included: in `insert("()").then(go(Left))` the
   motion runs on the text after the insert.
5. **A motion is all or nothing, per selection.** If one of its rules
   fails (`until('x')` with no `x` ahead), that selection stays where
   it was. `.or_end()` makes it go to the boundary instead.
6. **Guards are checked *before* an op**, on each selection as it is at
   that point. `.when(g)` runs the op where `g` holds and leaves the
   other selections untouched (not `filter`: nothing is dropped);
   `.otherwise(op)` runs for the rest, so `g` is checked once.
7. **`fallback` is checked *after* an op:** wherever the op left a
   selection unchanged, the fallback op runs. A different question
   from `when`, so a clearly different name.
8. **Repetition on three levels.** `.by(n)` is a *rule*: step n units
   (`go(Right).by(3)`: three chars); a motion with no rules has an
   implicit `by(1)`. `.repeat(n)` repeats a *motion*, everything on its
   left (`go(Right).over(word).over(blank).repeat(3)`: three words, as
   one motion). `.times(n)` repeats an *op*, effects included (vim
   `3dd`).
9. **`.step(…)` belongs to the whole command:** one undo step, `New` or
   joining the open one. Commands with only selection ops never touch
   history.

## Selection ops: `go(…)`

### Where the head goes: direction, unit, rules

```rust
go(Right)                      // one char right: an implicit .by(1)
go(Right).by(3)                // three chars
go(Left).until('\n')           // to just before the previous '\n' (vim T)
go(Right).through(')')         // to just after the next ')' (vim f, as a range)
go(Right).over(char::is_whitespace)        // skip whitespace
go(Right).over(blank).over(Same(class_of)) // rules add up: spaces, then one run
go(Down)                       // a line down, keeping the goal column
go(Down).by(10)                // PageDown-ish
go(LineStart)  go(LineEnd)  go(TextStart)  go(TextEnd)   // jumps
go(Offset(42))  go(Point { line: 3, column: 0 })
```

- **Rules add up in order**, like iterator adapters:
  `.over(blank).over(word)` skips whitespace, then a word.
- **`until` stops before the match, `through` after it.** Those are
  vim's `t` and `f` (in a between-chars model, `f`'s "on" the char is
  `through` as a range).
- **`.within(Line)`** limits the search: vim's `f` never leaves the
  line.
- **A rule that finds nothing** (`until('x')` with no `x` ahead) leaves
  that selection where it was; `.or_end()` goes to the boundary instead.
- **`by(n)` goes as far as it can:** up to `n` chars, failing only if it
  can't move at all. An arrow at the end of the text does nothing, vim's
  `5l` near the end goes to the end, and `fallback` still sees "already
  at the edge".
- **`until` already before a match doesn't move;** `through` then steps
  over the match.
- **Units:** `Char` by default; `.graphemes()` later, behind a cargo
  feature. `Up`/`Down` use the `Line` unit, which reads and keeps the
  goal column.

### What happens to the selection: actions

**Built:** the targets `LineStart`, `LineEnd`, `TextStart`, `TextEnd`.
A jump never fails (landing where it is changes nothing, which
`fallback` sees: smart Home); without rules it is only the jump; with
rules, they scan into the text, right from a start, left from an end
(`go(LineEnd).over(blank)`). Directions and targets share one
`ScanHeading` trait, so one `Travel` impl serves both.

**Built:** `Up`/`Down` with `by(n)` (no line patterns yet: the char
rules exist only for a `Direction`, so `go(Down).over(…)` doesn't
compile). They fail on the first or last line; the goal column
belongs to the head, read when the motion starts there and kept when
the head is where it ended. Lines come from the line index, only the
column is walked.

**Built** (`src/command/motion/action.rs`): `Move`, `.extend()`, `.select()`,
`.on(Start | End | Anchor)` (`Side`). Only one action per motion: the
methods exist on `Go<…, Move>` only, so a second one doesn't compile.
`Move` on a selection moves from the head, without collapsing first.

The rules say *where*. The action says *which end moves there and what
happens to the other one*. An action is a field of the motion builder,
not a step, so it can be written anywhere among the motion's rules
(but before any modifier).

| builder | anchor | head | used for |
|---|---|---|---|
| `go(…)` (default) | collapses to the head | where the motion ends | arrows, vim normal mode |
| `go(…).extend()` | stays | where the motion ends | Shift+arrows, vim visual mode |
| `go(…).select()` | where the motion starts | where it ends | helix `w`: select what it moved over |
| `go(…).on(Start)` | | | moves the **start** end: shrink or grow from the left |
| `go(…).on(End)` | | | the same for the right end |
| `go(…).on(Anchor)` | | | moves the anchor |

Rust note: `.move()` isn't possible, because `move` is a keyword (so
are `while`, `loop`, `if`, `in`). That's why moving is the default and
the rule names are `over`/`until`/`through`.

```rust
// shrinking and growing
go(Right).on(Start)                       // shrink from the left by a char
go(Left).on(End)                          // shrink from the right
go(Left).on(Start)                        // grow to the left
// helix "_" (trim whitespace off both ends):
go(Right).over(blank).on(Start).then(go(Left).over(blank).on(End))
```

When a shrink would cross the other end, the selection collapses there;
ends never cross (as in mapping, [ADR 8](../adr/0008-mapped-selections-keep-their-text.md)).

### Other selection ops, without scanning

```rust
collapse(Start) / collapse(End) / collapse(Head)   // CUA ← on a selection
flip()                                             // swap anchor and head
keep_primary()                                     // Esc in multi-cursor mode
select_all()
add_cursor(at)          // later: add_cursor_below() (needs Down)
keep(|text_of_sel| …)   // helix K: drop selections that don't match
split_lines()           // helix: one selection per line
```

## Edit ops

```rust
insert("x")                 // replace each selection with "x" (typing)
delete()                    // delete each selection (cursors: nothing)
insert_at(Head, "x")        // insert without replacing the selection
wrap("(", ")")              // surround each selection
replace(|old: &str| old.to_uppercase())     // later: needs the text of the selection
```

They combine with selection ops through `then`, which is how
operators work in vim:

```rust
go(Right).over(word).select().then(delete())         // vim dw: select, then act
insert("()").then(go(Left))                          // auto-pair: cursor between
go(LineEnd).then(insert("\n"))                       // vim o (open a line below)
```

The order of ops is the order of effects: in `insert("()").then(go(Left))`
the motion runs on the text *after* the insert, on the mapped cursor.

**Built:** `EditOp` (one edit per selection, inside it), `insert(s)` for
any `S: AsRef<str>`, `delete()` (cursors: nothing). The command collects
its change in `Run`; `Document::run` records it as one new undo step and
returns `Option<Patch>`, `None` when the text didn't change: an identity
patch would cost an allocation on every motion.
`a.then(b)` runs two passes, merged in between. The step goes from the
selections the command started with (the first op to replace them keeps
the old set in `Run`, moved, not copied) to the ones it ended with (set
by `Document::run`), so undo of a Backspace from parts gives back the
cursor, not the char it selected on the way.

## Combinators

**Built:** `SelectionOp` (an op on one selection; the modifiers are its
provided methods, as on `Iterator`), `when`/`otherwise`, `fallback`,
`collapse(Start | End | Head | Anchor)`, the guards `is_cursor` and
`is_selection` (any `Fn(&Selection) -> bool`). A modified op is one
pass over the selections, merged once. `fallback` counts a selection
as unchanged when its anchor and head are: the goal column is memory,
not position, or smart Home would stop toggling after `↑`/`↓`.

`m.repeat(n)` wraps the motion's rules (`Repeat<R>`), only for headings
that step (`Left`, `Right`, `Up`, `Down`): a round that fails is undone
and ends the repeating; only a failed first round fails the motion.
`op.times(n)` repeats a finished selection op, on each selection,
merged once, and exists on motions too
([ADR 20](../adr/0020-times-on-every-op.md)): a motion with an action
is an op, and the two differ: `go(Right).select().times(3)` selects the third char,
`go(Right).repeat(3).select()` all three.

| combinator | kind | meaning | example |
|---|---|---|---|
| `a.then(b)` | chaining | `a`, then `b` on the result | `go(…).select().then(delete())` |
| `a.when(g)` | modifier, checked before | `a` only for selections where `g` holds; others untouched | Backspace below |
| `a.when(g).otherwise(b)` | modifier, checked before | `a` where `g` holds, `b` elsewhere | CUA ← below |
| `a.fallback(b)` | modifier, checked after | `a`; where it changed nothing, `b` | smart Home below |
| `a.times(n)` | modifier | the op `n` times, effects included | vim `3dd` |
| `m.repeat(n)` | motion only | the motion `n` times, as one motion | `3w` as one motion |
| `cmd.step(s)` | command only | `Step::New` (default) or `Step::Join` | typing |

`when` is not `filter`: the other selections are kept, just not changed
by `a`. Dropping selections is `keep(…)`.

## A gallery: the same building blocks, different editors

### CUA (VS Code-like), as a later `presets::basic` set

```rust
let blank = |c: char| c == ' ' || c == '\t';
let word_right = go(Right).over(blank).over(Same(class_of));
let word_left  = go(Left).over(blank).over(Same(class_of));

// ← and →: move a cursor a char, collapse a selection to its side
let left  = go(Left).when(is_cursor).otherwise(collapse(Start));
let right = go(Right).when(is_cursor).otherwise(collapse(End));

doc.run(left);                         // ←
doc.run(go(Left).extend());            // Shift+←
doc.run(word_right);                   // Ctrl+→
doc.run(word_right.extend());          // Shift+Ctrl+→
doc.run(go(Down));                     // ↓, keeps the goal column
doc.run(go(LineEnd));                  // End

// smart Home: first non-blank; if already there, column 0
doc.run(go(LineStart).over(blank).fallback(go(LineStart)));

// Backspace: a cursor deletes the char before it, a selection itself
doc.run(go(Left).select().when(is_cursor).then(delete()).step(Join));

// Ctrl+Backspace: delete to the start of the word
doc.run(word_left.select().when(is_cursor).then(delete()));

// typing, with undo steps closed at word boundaries by a preset policy
let step = typing_groups.step_for("a");      // Step::New or Step::Join
doc.run(insert("a").step(step));
doc.run(insert(clipboard));                  // paste: a new step
```

### vim (normal mode)

```rust
let w = go(Right).over(Same(class_of)).over(char::is_whitespace);  // to the next word start
let e = go(Right).by(1).over(char::is_whitespace).over(Same(class_of));
doc.run(w.repeat(count));                             // 3w: one motion
doc.run(w.repeat(3).select().then(delete()));         // d3w: select three words, delete once
doc.run(w.select().then(delete()).times(3));          // 3dw: (select a word, delete it) × 3
doc.run(go(Right).through(c).within(Line));           // f{c}
doc.run(w.select().then(delete()));                   // dw
doc.run(e.select().then(delete()).then(insert_mode)); // cw (insert mode is the editor's)
doc.run(go(LineStart).then(go(Down).select()).then(delete()));   // dd
doc.run(go(Down).by(5));                              // 5j
// insert mode: one undo step for the whole session
doc.run(insert("h").step(Step::New));   // the first key after `i`
doc.run(insert("i").step(Step::Join));  // every key after it
```

### helix / kakoune (select, then act)

```rust
doc.run(go(Right).over(Same(class_of)).over(blank).select());   // w: selects the word
doc.run(go(LineStart).then(go(Right).through('\n').extend()));  // x: select the line
doc.run(delete());                                              // d: act on the selection
doc.run(keep_primary());                                        // ,
```

### Emacs

```rust
doc.run(go(LineEnd).select().then(delete()));     // C-k (the kill ring is the editor's)
```

## Undo steps: `Step::New` / `Step::Join`

The caller decides what *should* be one undo step; history decides
what *can* be. History already refuses a merge when something was
undone, the cursor moved in between, or the step ends at the save
point.

| editor | how it chooses |
|---|---|
| vim | `New` at the start of an insert session, `Join` until `Esc` |
| CUA | `presets::TypingGroups`: today's rule (same kind, word boundaries), moved out of `Document` |
| paste, anything big | `New` |

- A command without `.step(…)` is `New`.
- Selection-only commands never touch history.
- **Lazy groups:** an open step keeps its patches in a list and
  composes them once, when it closes (or when undo needs it). Then
  `Join` costs O(1) and long vim insert sessions stay cheap. This
  replaces `MAX_GROUP_EDITS`.

**Built:** `Step::{New, Join}` and `cmd.step(…)` on every command (the
outermost wins), recorded by `Document::run` with `record` or
`record_merged`; the lazy groups make a join O(1). A join reads the
step's end as set when the command ended, so `insert("()").then(go(Left))`
followed by a joined key is one step. `TypingGroups` is still to come.

## The escape hatch: immediate style

Every op has a closure form, for anything the builders can't say.
It's the same machinery: a closure is just another op.

```rust
// a hand-written motion: the head moves where the scanner ends
doc.run(motion(|s: &mut Scanner| {
    while s.peek().is_some_and(|c| c.is_ascii_digit()) { s.next(); }
}).extend());

// full control over the selection
doc.run(select_with(|s: &mut Scanner, sel: Selection| { /* … */ sel }));

// full control over the edit
doc.run(edit_with(|s: &mut Scanner, sel: Selection| Some(Edit::new(sel.range(), "x"))));

// or a rule inside a builder
go(Right).over_with(|s: &mut Scanner| { /* … */ })
```

## Speed: where it's won, and the budget

| how a command is built | cost per char scanned | cost per selection |
|---|---|---|
| builders (generic structs) | as a hand-written loop: monomorphized, inlined | one seek, O(log n) |
| stored in a keymap as `Box<dyn Command>` | **the same**: the inner loop is compiled inside the concrete type | + one virtual call |
| later: an enum read from a config file and interpreted | + a `match` per step | about the same |

- **Builders are types, not data.** `go(Right).over(blank).extend()`
  has a type like `Go<Right, Over<Blank>, Extend>`, as
  `iter.filter(f).map(g)` has `Map<Filter<Iter, F>, G>`. The compiler
  optimizes the whole chain.
- **Put dynamic dispatch on the outside.** `dyn` per selection costs
  nothing noticeable; `dyn` per char would. Even a keymap built at
  runtime keeps the per-char loops static.
- **No allocation per motion:** a small scanner (no stored path), and patterns
  don't collect text.
- **One edit op is one `Patch`,** built from sorted, non-overlapping
  edits in one pass, as today.
- **Later, without API changes:** selections are sorted, so the engine
  can reuse one `Scanner` and seek *forward* from the previous
  selection instead of from the root.

**Budget.** The existing commands get rebuilt on top of this API.
`benches/document.rs` must stay within about 10% of the hand-written
commands, measured side by side with `codegen-units = 1` (one cursor:
→← 105 ns, ↓↑ 380 ns, End/Home 182 ns, a typed char plus undo 326 ns). That's the middle point between easy and fast, made
measurable.

### Commands built at runtime (a vim parser, keymaps)

What a user types (`d3w`, `f{c}`) is mostly **values**: the count and
the char are runtime arguments to static builders (`repeat(n)`,
`through(c)`), at no cost. Only the *choice between* motions or
operators is structural: a `match` on keys returns a different type
per arm. That's what `.boxed()` is for, as `Box<dyn Iterator>` is:

```rust
let motions: HashMap<char, BoxedMotion> = hashmap! {
    'w' => go(Right).over(Same(class_of)).over(char::is_whitespace).boxed(),
    'j' => go(Down).boxed(),
};
fn vim(op: Option<Operator>, count: usize, motion: &BoxedMotion) -> BoxedCommand {
    let m = motion.clone().repeat(count);        // a boxed motion is still a motion
    match op {
        None             => m.boxed(),                          // 3w
        Some(Op::Delete) => m.select().then(delete()).boxed(),  // d3w
        Some(Op::Yank)   => m.select().boxed(),                 // y3w (+ the editor's register)
    }
}
doc.run(vim(op, count, &motions[&key]));
```

Where the cost lands:

| level | how often | static | `.boxed()` | interpreted enum (later) |
|---|---|---|---|---|
| building the command | per keystroke | free | a few allocations | a few allocations |
| each op | per selection | inlined | one virtual call | a `match` |
| each rule | per selection | inlined | inlined, inside the box | a `match` |
| each char scanned | often | inlined | **inlined** | a `match` on the pattern |

The rule: **dynamic glue outside, static loops inside.** Patterns are
concrete types or a small enum, never `Box<dyn Fn(char) -> bool>`, and
the per-char loop always lives inside a concrete rule. A seek costs
100–200 ns per selection; a virtual call per selection is noise.
Checked by benchmark: the same motion static and boxed, within the
usual budget.

## `Document` after this

```rust
impl Document {
    // state
    fn new() -> Self;    impl From<&str> for Document;
    fn text(&self) -> &PieceTree;
    fn selections(&self) -> &SelectionSet;
    fn set_selections(&mut self, s: SelectionSet);     // snapped to char boundaries

    // the one entry point for commands
    fn run(&mut self, command: impl Command) -> Outcome;

    // history
    fn undo(&mut self) -> Option<Patch>;    fn redo(&mut self) -> Option<Patch>;
    fn mark_saved(&mut self);               fn is_modified(&self) -> bool;
    fn history(&self) -> &History;          fn set_history_limit(&mut self, bytes: usize);
}
```

**Done:** gone from `Document`, rebuilt as commands: `move_left`,
`move_right`, `move_up`, `move_down`, `move_line_start`, `move_line_end`,
`move_text_start`, `move_text_end`, `insert`, `paste`, `delete_backward`,
`delete_forward`, `break_group`, and `MAX_GROUP_EDITS` with the built-in
word rule. `add_cursor` stays as a convenience. One gap: ↑ on the first
line goes to the text start with `go(Up).fallback(go(TextStart))`, but
loses the goal column there (every action forgets it).

## Later, and where it plugs in

| | where it plugs in |
|---|---|
| telling the editor what changed | a versioned change log, `version()` and `changes_since(v)`, pulled by consumers ([ADR 18](../adr/0018-a-change-log-instead-of-callbacks.md)); designed later |
| `Outcome`'s fields | what the immediate caller needs, e.g. whether the command had an effect (vim macros abort when `fw` finds nothing); **open** |
| `presets` | the CUA set above, a word definition, `TypingGroups` |
| graphemes | a unit for `go(…)` (`.graphemes()`), behind a feature |
| columns in UTF-16 and display cells | the `Line` unit (goal column) and `go(Point{…})` |
| views (splits) | `run` works on `(text, a view's selections)`; edits map the other views' selections too |
| anchors (bookmarks, diagnostics, vim marks) | positions mapped like selections, but not moved by commands |
| search, regex | a `Pattern` (`until(Regex)`) and `select_matches(…)` |
| undo tree | history only; `Step` stays |
| commands from config files | an interpreted enum that implements `Command` |
| a dry run (`preview(cmd) -> SelectionSet`) | for showing where a motion would go |
