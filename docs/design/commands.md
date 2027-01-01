# Commands

How editors describe what to do with the text and the selections, and
how texere runs it. texere gives the mechanism (reading the text,
moving and editing selections, undo steps); each editor decides what
its keys mean, and builds them from these parts
([ADR 13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md)).

Decisions: [13](../adr/0013-mechanism-in-texere-policy-in-the-editor.md) mechanism vs policy,
[14](../adr/0014-commands-are-descriptions-run-in-one-pass.md) commands as descriptions,
[15](../adr/0015-command-vocabulary.md) vocabulary,
[16](../adr/0016-the-caller-decides-undo-steps.md) undo steps,
[17](../adr/0017-runtime-commands-dynamic-outside-static-inside.md) runtime commands,
[18](../adr/0018-a-change-log-instead-of-callbacks.md) change log (proposed),
[19](../adr/0019-conditions-and-repetition.md) conditions and repetition,
[20](../adr/0020-times-on-every-op.md) `times` on every op,
[21](../adr/0021-or-end-keeps-the-goal-at-the-edge.md) `or_end`.

## Layers

```text
                ┌──────────────────────────────────────────────────┐
  the editor    │ keymap: Key → Command      (vim / helix / CUA)   │
                └───────────────────────┬──────────────────────────┘
                                        │ doc.run(&mut view, command)
  ┌─────────────────────────────────────▼────────────────────────────┐
  │ document    Document: text + history + change log; tracked       │
  │             selections; run, undo, redo. Changes state, alone.   │
  ├──────────────────────────────────────────────────────────────────┤
  │ command     the builders (go, insert, delete, …), modifiers      │
  │             (when, otherwise, fallback, times), then, step, and  │
  │             the engine that runs a command over every region     │
  ├────────────────────┬──────────────────────┬──────────────────────┤
  │ selection          │ history              │ text                 │
  │ Regions, Region,   │ Transaction, History │ PieceTree, Scanner   │
  │ map, merge         │ (lazy groups)        │                      │
  ├────────────────────┴──────────────────────┴──────────────────────┤
  │ change      Patch, Edit: the currency between all layers         │
  └──────────────────────────────────────────────────────────────────┘
```

## The base: `Scanner` (text layer)

A position in the text that reads chars in both directions:
`PieceTree::scanner(offset)`, then `peek`, `peek_back`, `next` (it is
an `Iterator`), `prev` and `offset`. Seeking costs O(log n) once;
after that each char is O(1): inside a chunk it's a pointer bump,
crossing to another piece in the same leaf is O(1), and to another
leaf a seek from the root. Nothing is allocated, and a scanner is
small (80 bytes), so motions make one per region.

Not "Cursor": in this API a cursor is the caret (`Regions::cursor`,
`Region::cursor`).

**Patterns** say what a rule looks for: a `char` (`until('\n')`), or
any `Fn(char) -> bool` (`over(char::is_whitespace)`).

## A command is a description, run in one pass

Like iterators: building a chain does nothing yet. `doc.run(&mut view, cmd)`
consumes it, the way `collect()` consumes an iterator.

```text
iterator:  source       →  adapters (map, filter)  →  consumer (collect)
command:   regions      →  ops (motions, edits)    →  doc.run
```

A command is made of **ops**, of two kinds:

| op | per region, it… | the text |
|---|---|---|
| **selection op** | scans and returns a new region | unchanged |
| **edit op** | returns an optional `Edit` (a range plus new text) | one `Patch` for all regions |

`then` joins commands. The engine runs the ops in order:

```text
catch the view's selection up (one compare if current)
for each op:
    selection op: for each region, in place: seek a Scanner, scan
                  then merge, only if regions now collide
    edit op:      for each region: → Option<Edit>
                  → one Patch → apply to the text → map the regions in place
the patches of all edit ops → composed into ONE undo step
return whether the text changed (the patch: last_patch)
```

So one `doc.run` is one undo step at most, however many ops it has.
The step goes from the selection the command started with to the one
it ended with: undo of a Backspace built from parts gives back the
cursor, not the char it selected on the way. That first selection is
copied only when an edit follows an op in the same command: `then`
asks its second part (`Command::edits`, a constant in the concrete
type), and otherwise ops change the selection with nothing copied.

## Terms and grammar

From small to large:

| term | what it is | input → output | examples |
|---|---|---|---|
| **Pattern** | what to look for, one char at a time | `char` → bool | `'x'`, `char::is_whitespace` |
| **Rule** | one instruction that moves a scanner | position → position, or *fails* | `.by(n)`, `.over(p)`, `.until(p)`, `.through(p)` |
| **Motion** | where to go: a **heading** plus rules in order | position → position, or fails | `go(Right).over(blank).over(word)`, `go(LineEnd)` |
| **Action** | which end of the region the motion moves, and what happens to the other end | (region, motion) → region | *move* (default), `.extend()`, `.select()`, `.on(Start)` |
| **Op** | one thing done to every region | per region: a new region, or an edit | a motion with its action, `collapse(Start)`, `insert("x")`, `delete()` |
| **Modifier** | changes *when* or *how often* a selection op applies | op → op | `.when(guard)`, `.otherwise(op)`, `.fallback(op)`, `.times(n)` |
| **Command** | ops in order, joined by `.then`; what `doc.run` executes; at most one undo step | document → document | `go(Left).select().then(delete())` |

Supporting words:

- **Heading:** where `go` heads. A **direction**, `Left`/`Right`, in
  text order (in right-to-left text, `Right` still means "towards the
  end of the text"); a **target**, `LineStart`, `LineEnd`,
  `TextStart`, `TextEnd`, a jump; or `Up`/`Down`, by lines.
- **Side:** an end of a region. `Start`/`End` go by text order;
  `Head`/`Anchor` by role.
- **Guard:** a test on one region: `is_cursor`, `is_selection`, any
  `Fn(&Regions) -> bool`.

How they connect:

```text
Command      :=  SelectionOp | EditOp
              |  Command.then(Command)
              |  Command.step(New | Join)

SelectionOp  :=  Motion | collapse(Side)
              |  SelectionOp Modifier
Modifier     :=  .when(Guard) [.otherwise(SelectionOp)]
              |  .fallback(SelectionOp)  |  .times(n)

Motion       :=  go(Left | Right) ( CharRule | .repeat(n) )*  [Action]
              |  go(Up | Down)    ( .by(n)  | .repeat(n) )*  [.or_end()]  [Action]
              |  go(Target)       CharRule*                  [Action]
                                   -- no rule at all: an implicit .by(1),
                                   -- or only the jump for a target
CharRule     :=  .by(n) | .over(Pattern) | .until(Pattern) | .through(Pattern)
Action       :=  .extend() | .select() | .on(Side)

EditOp       :=  insert(text) | delete() | edit_with(|site| …)
```

The semantics:

1. **A motion is already an op.** `go(Left)` can be run as it is;
   `.then` is only for chaining.
2. **Building order is fixed by the types:** first the motion (rules
   and one action, in any order among themselves), then modifiers,
   then `.then` and `.step`. After `.when(…)` the value is an op, and
   `.over` no longer exists on it; a second action doesn't compile.
3. **Modifiers apply to the selection op on their left**, `.then` and
   `.step` to the whole command on their left. A modifier works on one
   selection at a time, so it exists only on selection ops:
   `a.then(b).times(3)` doesn't compile.
4. **Ops in a chain run in order; each sees the result of the one
   before**, the text included: in `insert("()").then(go(Left))` the
   motion runs on the text after the insert, on the mapped cursor.
5. **A motion is all or nothing, per region.** If one of its rules
   fails (`until('x')` with no `x` ahead), that region stays where
   it was.
6. **Guards are checked *before* an op**, on each region as it is at
   that point. `.when(g)` runs the op where `g` holds and leaves the
   other regions untouched (not `filter`: nothing is dropped);
   `.otherwise(op)` runs for the rest, so `g` is checked once.
7. **`fallback` is checked *after* an op:** wherever the op left a
   region unchanged (the same anchor and head; the goal column
   doesn't count), the fallback op runs on it as it was.
8. **Repetition on three levels.** `.by(n)` is a *rule*: step `n`
   chars, or lines for `Up`/`Down`. `.repeat(n)` repeats a *motion's
   rules*, everything on its left, as one motion
   (`go(Right).over(word).over(blank).repeat(3)`: three words); only
   headings that step have it. `.times(n)` repeats a *selection op*,
   action included: `go(Right).select().times(3)` selects the third
   char, `go(Right).repeat(3).select()` all three.
9. **`.step(…)` belongs to the whole command;** the outermost wins.
   Commands that don't change the text never touch history.

## Selection ops

### Where the head goes: headings and rules

```rust
go(Right)                      // one char right: an implicit .by(1)
go(Right).by(3)                // three chars
go(Left).until('\n')           // to just after the previous '\n'
go(Right).through(')')         // to just after the next ')'
go(Right).over(char::is_whitespace)   // skip whitespace
go(Right).over(blank).over(word)      // rules add up: spaces, then a word
go(Down)                       // a line down, in the goal column
go(Down).by(10)                // ten lines
go(LineStart)  go(LineEnd)  go(TextStart)  go(TextEnd)   // jumps
go(LineStart).over(blank)      // past the indentation
```

- **Rules add up in order**, like iterator adapters.
- **`until` stops before the match, `through` after it.** Already
  before a match, `until` doesn't move; `through` then steps over it.
  A rule that finds nothing fails the motion.
- **`by(n)` goes as far as it can:** up to `n` steps, failing only if
  it can't move at all. An arrow at the end of the text does nothing,
  vim's `5l` near the end goes to the end, and `fallback` still sees
  "already at the edge".
- **A target jumps, then its rules scan into the text:** right from a
  start, left from an end (`go(LineEnd).over(blank)`: back over
  trailing spaces). A jump never fails; landing where it is changes
  nothing, which `fallback` sees (smart Home). `LineEnd` stops before
  the `\n` ([ADR 2](../adr/0002-only-newline-breaks-lines.md)).
- **`Up`/`Down` move by lines, into the goal column**, or to the end
  of a shorter line. They fail on the first or last line;
  `.or_end()` goes to the text's edge there instead, still a vertical
  move ([ADR 21](../adr/0021-or-end-keeps-the-goal-at-the-edge.md)). The goal
  column belongs to the head: read when the motion starts there, kept
  when the head is where it ended; every other motion forgets it.
  Lines come from the line index, so only the column is walked.
  Columns count chars.

### What happens to the selection: actions

The rules say *where*. The action says *which end moves there and what
happens to the other one*. It can be written anywhere among the
motion's rules, but before any modifier, and a motion has one.

| builder | anchor | head | used for |
|---|---|---|---|
| `go(…)` (default) | becomes the head | where the motion ends | arrows, vim normal mode |
| `go(…).extend()` | stays | where the motion ends | Shift+arrows, vim visual mode |
| `go(…).select()` | where the motion starts | where it ends | helix `w`: select what it moved over |
| `go(…).on(Start)` | | | moves the **start** end: shrink or grow from the left |
| `go(…).on(End)` | | | the same for the right end |
| `go(…).on(Anchor)` | | | moves the anchor, which may pass the head |

The default moves from the head without collapsing the selection
first; collapsing is a composition (the CUA ← below).

```rust
go(Right).on(Start)            // shrink from the left by a char
go(Left).on(End)               // shrink from the right
go(Left).on(Start)             // grow to the left
// helix "_" (trim whitespace off both ends):
go(Right).over(blank).on(Start).then(go(Left).over(blank).on(End))
```

When a shrink would cross the other end, the selection collapses there;
`Start` and `End` never cross (as in mapping,
[ADR 8](../adr/0008-mapped-selections-keep-their-text.md)).

### Without scanning

`collapse(Start | End | Head | Anchor)`: a cursor at that end of the
selection (CUA ← on a selection, vim's `Esc` in visual mode).

## Edit ops

```rust
insert("x")      // replace each region with "x"; a cursor inserts it (typing)
delete()         // delete each region (cursors: nothing)
edit_with(f)     // replace each region with what f returns for it
```

`insert` takes any `S: AsRef<str>`: a `&'static str` in a keymap, a
`String` built at runtime. An edit op makes at most one edit per
region, inside it, so the edits never overlap. An edit that reaches
further (Backspace takes the char *before* a cursor) is a selection op
first and the edit after it, which is how operators work in vim:

```rust
go(Right).over(word).select().then(delete())   // vim dw: select, then act
insert("()").then(go(Left))                    // auto-pair: cursor between
go(LineEnd).then(insert("\n"))                 // vim o (open a line below)
```

### An edit for each region: `edit_with`

`insert` and `delete` make the same edit at every region. Paste with
several cursors, case changes, surround and numbering need one that
depends on the region: `edit_with(f)` calls `f` for each region, in
document order, and replaces the region's text with what it returns
(`None`: leave it). It is the closure form of an edit op, the first of
the escape hatches (`motion(|…|)` and `select_with` may follow).

```rust
pub fn edit_with<F, T>(f: F) -> EditWith<F>
where
    F: Fn(&Site<'_>) -> Option<T>,
    T: Into<Cow<'static, str>>;
```

`f` sees a `Site`: the `region`, its `index`, the `count` of regions,
whether it `is_primary`, `selected()` (the region's text, read only
when asked for, borrowed when it lies in one piece) and `text()` (the
whole text). `Site` is `#[non_exhaustive]`, so it can grow without
breaking closures. `f` returns a `String` when it builds text, a
`&'static str` when it doesn't (`Some("")` deletes), with no copy for
that; text borrowed from a capture is cloned. `Fn`, not `FnMut`: a
stored command runs again, and `index` covers what a counter would.

```rust
edit_with(|s| Some(s.selected().to_uppercase()))           // upper case
edit_with(|s| Some(format!("({})", s.selected())))         // surround
edit_with(|s| Some((s.index + 1).to_string()))             // number the cursors
edit_with(move |s| Some(if lines.len() == s.count {        // paste: a line each,
    lines[s.index].clone()                                 // or all of it at each
} else {
    clipboard.clone()
}))
go(LineStart).on(Start).then(go(LineEnd).on(End))          // whole lines, then
    .then(edit_with(|s| Some(toggle_comment(&s.selected()))))   // rewrite them
```

**The whole region, never part of it.** `f` can't name a range, so its
edit stays inside its region by construction, as every edit op's
does. What reaches further (the indent of the next line) is a motion
first, as Backspace is.

**Where the regions land.** Typing over a selection leaves a cursor
after the new text, and so does `insert`. After a case change, a
surround or a paste over a selection, the user expects the selection
kept, so `edit_with` places the regions on their new text:

| region | after `edit_with` |
|---|---|
| a replaced selection | selects its new text, in the same direction |
| a cursor that got text | a cursor after it, as after typing |
| a selection replaced with `""` | a cursor where it was; cursors on one point merge |
| left alone (`None`) | moves with the text before it, the same size |

Typing's landing is one op away, `edit_with(paste).then(collapse(End))`,
while from a collapsed cursor the selection could not be found again.
One rule, not a choice on the op: one behaviour to learn.

The regions are placed from each edit's new length, in one pass, not
mapped through the patch with other `Assoc`s: regions may touch
(`[ab][cd]`), and an end mapped past text inserted at it would take in
the next region's new text. Surrounding both gives `[(ab)][(cd)]`, not
a first region that swallowed the second's `(`.

**Not yet:** several edits in one region. Indenting 1000 selected
lines replaces all of them, so the patch holds the new text and its
inverse the old, where 1000 inserts of 4 spaces would hold 4000 bytes;
fine for what is selected by hand. If it shows, an `edits_with`
(several ranges per region) or trimming the common prefix and suffix
of old and new text can follow. `insert_at(side, s)` stays its own op
(one small edit at a known place, no closure); `wrap(a, b)` is two
edits, so it waits for that case or is `edit_with` with `format!`.

## Combinators

| combinator | on | meaning | example |
|---|---|---|---|
| `a.then(b)` | any command | `a`, then `b` on the result; two passes, merged in between | `go(…).select().then(delete())` |
| `a.when(g)` | selection op | `a` only where `g` holds; other regions untouched | Backspace below |
| `a.when(g).otherwise(b)` | selection op | `a` where `g` holds, `b` elsewhere | CUA ← below |
| `a.fallback(b)` | selection op | `a`; where it changed nothing, `b` | smart Home below |
| `a.times(n)` | selection op | the op `n` times on each selection | `n` presses of ↓ |
| `m.repeat(n)` | motion that steps | its rules `n` times, as one motion | vim `3w` |
| `cmd.step(s)` | any command | `Step::New` (default) or `Step::Join` | typing |

A modified op is still one pass over the regions, merged once at
the end. `when` is not `filter`: the other regions are kept, just
not changed by `a`.

## A gallery: the same building blocks, different editors

`view` is a selection (`let mut view = doc.cursor(0)?`); the
`Result`s are left out. The word and blank classes are the editor's:

```rust
let blank = |c: char| c == ' ' || c == '\t';
let word = |c: char| c.is_alphanumeric() || c == '_';
```

### CUA (VS Code-like)

```rust
let word_right = go(Right).over(blank).over(word);
let word_left = go(Left).over(blank).over(word);

// ← and →: move a cursor a char, collapse a selection to its side
let left = go(Left).when(is_cursor).otherwise(collapse(Start));
let right = go(Right).when(is_cursor).otherwise(collapse(End));

doc.run(&mut view, &left);               // ←
doc.run(&mut view, go(Left).extend());   // Shift+←
doc.run(&mut view, &word_right);         // Ctrl+→
doc.run(&mut view, word_right.extend()); // Shift+Ctrl+→
doc.run(&mut view, go(Down));            // ↓, in the goal column
doc.run(&mut view, go(Up).or_end());     // ↑, on the first line to the start
doc.run(&mut view, go(LineEnd));         // End

// smart Home: first non-blank; if already there, column 0
doc.run(&mut view, go(LineStart).over(blank).fallback(go(LineStart)));

// Backspace: a cursor deletes the char before it, a selection itself
doc.run(&mut view, go(Left).select().when(is_cursor).then(delete()));

// Ctrl+Backspace: delete to the start of the word
doc.run(&mut view, word_left.select().when(is_cursor).then(delete()));

doc.run(&mut view, insert("a"));         // typing
doc.run(&mut view, insert("b").step(Step::Join));   // within a word: one undo step
doc.run(&mut view, insert(clipboard));   // paste: a new step
// paste with several cursors: a line each, typing's landing
doc.run(&mut view, edit_with(paste_lines).then(collapse(End)));
```

### vim (normal mode)

```rust
let w = go(Right).over(word).over(char::is_whitespace);  // to the next word start
doc.run(&mut view, w.repeat(3));                          // 3w: one motion
doc.run(&mut view, w.select().then(delete()));            // dw
doc.run(&mut view, w.repeat(3).select().then(delete()));  // d3w: one delete
doc.run(&mut view, go(Right).select().then(delete()));    // x
doc.run(&mut view, go(Down).by(5));                       // 5j
doc.run(&mut view, go(LineEnd).then(insert("\n")));       // o
// insert mode: one undo step for the whole session
doc.run(&mut view, insert("h"));           // the first key after `i`
doc.run(&mut view, insert("i").step(Step::Join));     // every key after it, until Esc
```

### helix / kakoune (select, then act)

```rust
doc.run(&mut view, go(Right).over(word).over(blank).select());  // w: selects the word
doc.run(&mut view, go(LineStart).then(go(Right).through('\n').extend()));  // x: select the line
doc.run(&mut view, delete());                                   // d: act on the selection
```

### Emacs

```rust
doc.run(&mut view, go(LineEnd).select().then(delete()));   // C-k (the kill ring is the editor's)
```

## Undo steps: `Step::New` / `Step::Join`

Every command that changes the text is one undo step: a new one by
default, or joined to the last with `.step(Step::Join)`. The caller
decides what *should* be one step; history decides what *can* be, and
records a new step instead when a join makes no sense: after an undo,
when the selection moved in between (the last step didn't end where
this one starts), or when the last step ends at the save point
([ADR 16](../adr/0016-the-caller-decides-undo-steps.md)).

| editor | how it chooses |
|---|---|
| vim | `New` at the start of an insert session, `Join` until `Esc` |
| CUA | `Join` while typing within a word, `New` at a word boundary |
| paste, anything big | `New` |

A join costs O(1): history keeps the joined changes as parts of an
open group and composes them once, when the step is needed whole (an
undo, a new step, a save).

## Performance

- **Builders are types, not data.** `go(Right).over(blank).extend()`
  has a type like `Go<Right, Over<F>, Extend>`, as
  `iter.filter(f).map(g)` has `Map<Filter<Iter, F>, G>`; the compiler
  builds one loop for the whole chain, as fast as a hand-written one.
- **Per region:** one seek, O(log n), and no allocation: a motion
  reads through a small scanner, and patterns don't collect text.
- **Each op's loop is compiled once, as its own function**
  (`run_each`, `edit_each`, never inlined), and the op is called in
  one place inside it, so it inlines there. A static call and a
  `dyn Command` call reach the same code: a command costs the same
  alone, in a big program and through a keymap, within 3% or 2 ns.
  Inlined into its callers instead, the loop was as fast as the
  program around it let it be, 5–11% apart from one program to
  another ([benchmarks](../benchmarks.md#the-loop-as-a-boundary-2026-12-31)).
- **The selection changes in place,** with no allocation for one
  region, and merges only where regions collide
  ([selection](selection.md#changed-in-place)).
- **One edit op is one `Patch`,** built from the sorted,
  non-overlapping edits in one pass.
- **Where regions land is a constant of the op** (`EditOp`'s hidden
  `SELECTS_NEW_TEXT`): `insert` and `delete` map them through the patch,
  `edit_with` places them on their new text in one pass, O(regions).
  Each op's loop has one of the two compiled in, no branch; `edit_with`
  making `insert`'s own edit is 1–2% faster than `insert`
  ([benchmarks](../benchmarks.md#edit_with-an-edit-from-a-closure-2027-01-01)).
- **A command can be stored as `Box<dyn Command>`** and run by
  reference (`doc.run(&mut view, &*command)`): one virtual call per run, while
  its per-char loops stay compiled inside the concrete type
  ([ADR 17](../adr/0017-runtime-commands-dynamic-outside-static-inside.md)).

Measurements: [benchmarks](../benchmarks.md#command-budget-gorightgoleft-against-the-arrows).
