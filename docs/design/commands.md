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
                                        │ doc.run(command)
  ┌─────────────────────────────────────▼────────────────────────────┐
  │ document    Document: text + selections + history; run, undo,    │
  │             redo, save marker. The one place that changes state. │
  ├──────────────────────────────────────────────────────────────────┤
  │ command     the builders (go, insert, delete, …), modifiers      │
  │             (when, otherwise, fallback, times), then, step, and  │
  │             the engine that runs a command over every selection  │
  ├────────────────────┬──────────────────────┬──────────────────────┤
  │ selection          │ history              │ text                 │
  │ Selection,         │ Transaction, History │ PieceTree, Scanner   │
  │ SelectionSet,      │ (lazy groups)        │                      │
  │ map, merge         │                      │                      │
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
small (80 bytes), so motions make one per selection.

Not "Cursor": in this API a cursor is the caret (`Selection::cursor`,
`add_cursor`).

**Patterns** say what a rule looks for: a `char` (`until('\n')`), or
any `Fn(char) -> bool` (`over(char::is_whitespace)`).

## A command is a description, run in one pass

Like iterators: building a chain does nothing yet. `doc.run(cmd)`
consumes it, the way `collect()` consumes an iterator.

```text
iterator:  source       →  adapters (map, filter)  →  consumer (collect)
command:   selections   →  ops (motions, edits)    →  doc.run
```

A command is made of **ops**, of two kinds:

| op | per selection, it… | the text |
|---|---|---|
| **selection op** | scans and returns a new selection | unchanged |
| **edit op** | returns an optional `Edit` (a range plus new text) | one `Patch` for all selections |

`then` joins commands. The engine runs the ops in order:

```text
for each op:
    selection op: for each selection: seek a Scanner, scan → new selection
                  then normalize (sort, merge)
    edit op:      for each selection: → Option<Edit>
                  → one Patch → apply to the text → map the selections
the patches of all edit ops → composed into ONE undo step
return that step's patch, or None if the text didn't change
```

So one `doc.run` is one undo step at most, however many ops it has.
The step goes from the selections the command started with to the
ones it ended with: undo of a Backspace built from parts gives back
the cursor, not the char it selected on the way.

## Terms and grammar

From small to large:

| term | what it is | input → output | examples |
|---|---|---|---|
| **Pattern** | what to look for, one char at a time | `char` → bool | `'x'`, `char::is_whitespace` |
| **Rule** | one instruction that moves a scanner | position → position, or *fails* | `.by(n)`, `.over(p)`, `.until(p)`, `.through(p)` |
| **Motion** | where to go: a **heading** plus rules in order | position → position, or fails | `go(Right).over(blank).over(word)`, `go(LineEnd)` |
| **Action** | which end of the selection the motion moves, and what happens to the other end | (selection, motion) → selection | *move* (default), `.extend()`, `.select()`, `.on(Start)` |
| **Op** | one thing done to every selection | per selection: a new selection, or an edit | a motion with its action, `collapse(Start)`, `insert("x")`, `delete()` |
| **Modifier** | changes *when* or *how often* a selection op applies | op → op | `.when(guard)`, `.otherwise(op)`, `.fallback(op)`, `.times(n)` |
| **Command** | ops in order, joined by `.then`; what `doc.run` executes; at most one undo step | document → document | `go(Left).select().then(delete())` |

Supporting words:

- **Heading:** where `go` heads. A **direction**, `Left`/`Right`, in
  text order (in right-to-left text, `Right` still means "towards the
  end of the text"); a **target**, `LineStart`, `LineEnd`,
  `TextStart`, `TextEnd`, a jump; or `Up`/`Down`, by lines.
- **Side:** an end of a selection. `Start`/`End` go by text order;
  `Head`/`Anchor` by role.
- **Guard:** a test on one selection: `is_cursor`, `is_selection`, any
  `Fn(&Selection) -> bool`.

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

EditOp       :=  insert(text) | delete()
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
5. **A motion is all or nothing, per selection.** If one of its rules
   fails (`until('x')` with no `x` ahead), that selection stays where
   it was.
6. **Guards are checked *before* an op**, on each selection as it is at
   that point. `.when(g)` runs the op where `g` holds and leaves the
   other selections untouched (not `filter`: nothing is dropped);
   `.otherwise(op)` runs for the rest, so `g` is checked once.
7. **`fallback` is checked *after* an op:** wherever the op left a
   selection unchanged (the same anchor and head; the goal column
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
insert("x")      // replace each selection with "x"; a cursor inserts it (typing)
delete()         // delete each selection (cursors: nothing)
```

`insert` takes any `S: AsRef<str>`: a `&'static str` in a keymap, a
`String` built at runtime. An edit op makes at most one edit per
selection, inside it, so the edits never overlap. An edit that reaches
further (Backspace takes the char *before* a cursor) is a selection op
first and the edit after it, which is how operators work in vim:

```rust
go(Right).over(word).select().then(delete())   // vim dw: select, then act
insert("()").then(go(Left))                    // auto-pair: cursor between
go(LineEnd).then(insert("\n"))                 // vim o (open a line below)
```

## Combinators

| combinator | on | meaning | example |
|---|---|---|---|
| `a.then(b)` | any command | `a`, then `b` on the result; two passes, merged in between | `go(…).select().then(delete())` |
| `a.when(g)` | selection op | `a` only where `g` holds; other selections untouched | Backspace below |
| `a.when(g).otherwise(b)` | selection op | `a` where `g` holds, `b` elsewhere | CUA ← below |
| `a.fallback(b)` | selection op | `a`; where it changed nothing, `b` | smart Home below |
| `a.times(n)` | selection op | the op `n` times on each selection | `n` presses of ↓ |
| `m.repeat(n)` | motion that steps | its rules `n` times, as one motion | vim `3w` |
| `cmd.step(s)` | any command | `Step::New` (default) or `Step::Join` | typing |

A modified op is still one pass over the selections, merged once at
the end. `when` is not `filter`: the other selections are kept, just
not changed by `a`.

## A gallery: the same building blocks, different editors

The word and blank classes are the editor's:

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

doc.run(&left);                          // ←
doc.run(go(Left).extend());              // Shift+←
doc.run(&word_right);                    // Ctrl+→
doc.run(word_right.extend());            // Shift+Ctrl+→
doc.run(go(Down));                       // ↓, in the goal column
doc.run(go(Up).or_end());                // ↑, on the first line to the start
doc.run(go(LineEnd));                    // End

// smart Home: first non-blank; if already there, column 0
doc.run(go(LineStart).over(blank).fallback(go(LineStart)));

// Backspace: a cursor deletes the char before it, a selection itself
doc.run(go(Left).select().when(is_cursor).then(delete()));

// Ctrl+Backspace: delete to the start of the word
doc.run(word_left.select().when(is_cursor).then(delete()));

doc.run(insert("a"));                    // typing
doc.run(insert("b").step(Step::Join));   // within a word: one undo step
doc.run(insert(clipboard));              // paste: a new step
```

### vim (normal mode)

```rust
let w = go(Right).over(word).over(char::is_whitespace);  // to the next word start
doc.run(w.repeat(3));                                     // 3w: one motion
doc.run(w.select().then(delete()));                       // dw
doc.run(w.repeat(3).select().then(delete()));             // d3w: one delete
doc.run(go(Right).select().then(delete()));               // x
doc.run(go(Down).by(5));                                  // 5j
doc.run(go(LineEnd).then(insert("\n")));                  // o
// insert mode: one undo step for the whole session
doc.run(insert("h"));                      // the first key after `i`
doc.run(insert("i").step(Step::Join));     // every key after it, until Esc
```

### helix / kakoune (select, then act)

```rust
doc.run(go(Right).over(word).over(blank).select());             // w: selects the word
doc.run(go(LineStart).then(go(Right).through('\n').extend()));  // x: select the line
doc.run(delete());                                              // d: act on the selection
```

### Emacs

```rust
doc.run(go(LineEnd).select().then(delete()));   // C-k (the kill ring is the editor's)
```

## Undo steps: `Step::New` / `Step::Join`

Every command that changes the text is one undo step: a new one by
default, or joined to the last with `.step(Step::Join)`. The caller
decides what *should* be one step; history decides what *can* be, and
records a new step instead when a join makes no sense: after an undo,
when the selections moved in between (the last step didn't end where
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
- **Per selection:** one seek, O(log n), and no allocation: a motion
  reads through a small scanner, and patterns don't collect text.
- **One edit op is one `Patch`,** built from the sorted,
  non-overlapping edits in one pass.
- **A command can be stored as `Box<dyn Command>`** and run by
  reference (`doc.run(&*command)`): one virtual call per run, while
  its per-char loops stay compiled inside the concrete type
  ([ADR 17](../adr/0017-runtime-commands-dynamic-outside-static-inside.md)).

Measurements: [benchmarks](../benchmarks.md#command-budget-gorightgoleft-against-the-arrows).
