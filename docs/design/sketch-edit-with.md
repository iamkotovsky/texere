# Sketch: `edit_with`, an edit computed for each region

Status: sketch, for review. Once settled it moves into
[commands](commands.md) and this file goes.

## The problem

The edit ops give every region the same edit: `insert(s)` puts the
same `s` at every region, `delete()` removes every region's text.
Much of what an editor does with several cursors needs an edit that
depends on the region:

| what | each region's new text |
|---|---|
| paste with several cursors | line `i` of the clipboard for region `i` |
| upper, lower, title case | its text, changed |
| surround | `(` + its text + `)` |
| comment or indent lines (selected first) | its lines, changed |
| number the cursors | `1`, `2`, `3`, … |
| sort or reverse lines (selected first) | its lines, reordered |

Today each of these needs a new op inside the crate. `edit_with` is
the one op that lets the editor write them: the closure form of an
edit, the first of the escape hatches in the plan (`motion(|…|)`,
`select_with`, `edit_with`).

## The proposal

```rust
pub fn edit_with<F, T>(f: F) -> EditWith<F>
where
    F: Fn(&Site<'_>) -> Option<T>,
    T: Into<Cow<'static, str>>;
```

The closure gets one region at a time and returns its new text, or
`None` to leave it alone. The new text replaces the region's whole
text: a cursor gets it inserted.

```rust
/// One region, as an edit op sees it.
#[non_exhaustive]
pub struct Site<'a> {
    /// The region, as it is before the command's edits.
    pub region: Region,
    /// Its place in document order, from 0.
    pub index: usize,
    /// How many regions there are: paste splits the clipboard by it.
    pub count: usize,
    /// Whether it is the primary region.
    pub is_primary: bool,
    text: &'a PieceTree,
}

impl<'a> Site<'a> {
    /// The region's text: borrowed when it lies in one piece, as
    /// `line(n)` is. Read only when asked for: paste never reads it.
    pub fn selected(&self) -> Cow<'a, str>;
    /// The whole text, for what lies around the region (the indent
    /// of the line above).
    pub fn text(&self) -> &'a PieceTree;
}
```

The gallery, as an editor would write it:

```rust
// Upper case.
edit_with(|s| Some(s.selected().to_uppercase()))

// Surround.
edit_with(|s| Some(format!("({})", s.selected())))

// Paste: one line per cursor when the counts match, else all of it.
edit_with(move |s| Some(match &lines {
    lines if lines.len() == s.count => lines[s.index].clone(),
    _ => whole.clone(),
}))

// Number the cursors.
edit_with(|s| Some((s.index + 1).to_string()))

// Toggle comments: select whole lines, then rewrite them.
go(LineStart).on(Start)
    .then(go(LineEnd).on(End))
    .then(edit_with(|s| Some(toggle_comment(&s.selected()))))
```

### Why these types

- **`Fn`, not `FnMut`.** Ops are run by `&self`, so a stored command
  can run again; `index` covers what a counter would be for.
- **`T: Into<Cow<'static, str>>`.** The closure returns a `String`
  when it builds text, a `&'static str` when it doesn't
  (`Some("")` deletes), with no copy for the second. Text borrowed
  from a capture (`&lines[i]`) can't come out of an `Fn` without a
  lifetime on `EditWith`; it is cloned instead. One allocation per
  region, next to an edit that copies the text anyway (the patch
  owns its inserts, and the inverse the deleted text).
- **`Site`, not arguments.** `|s|` and not `|index, region, text|`:
  `#[non_exhaustive]` lets fields and methods be added later (the
  region's line, a char count) without breaking closures. The
  region's text is a method, so an op that doesn't need it (paste,
  numbering) doesn't pay for reading it.
- **The whole region, never part of it.** The closure can't name a
  range, so its edit stays inside its region by construction: the
  rule every edit op keeps, which is what makes one patch from all
  the edits always valid (regions are sorted and apart).

## Where the regions land

`insert` types: a replaced selection collapses to a cursor after the
new text, as typing over it does (`Region::map`). That is wrong for
most of the table above: after upper-casing a selection, the user
expects it still selected.

**Proposed: the region selects its new text, in the same direction;
a cursor stays a cursor, after the new text (as after typing).**
Upper case keeps the selection; paste at a cursor leaves the cursor
after the paste; an edit that empties a selection leaves a cursor
where it was. Editors that want the typing behaviour compose it:

```rust
edit_with(paste).then(collapse(End)) // VS Code's paste over a selection
```

This default keeps what the closure made findable; collapsing it is
one op away, while the other way round the selection would be lost.

Not by `Region::map` with other `Assoc`s: regions may touch
(`he[llo][ wo]rld`), and an end mapped `After` would take in the
text inserted at the start of the next region. The engine knows each
region's new length, so it places them directly (below).

## The engine

`edit_each` stays the one loop for all edit ops. It gains one
compile-time choice, a hidden associated const on `EditOp`
(`SELECTS_NEW_TEXT`, `false` for `insert` and `delete`):

- `false`: as today, `map_in_place` through the patch.
- `true`: one pass over the regions with a running shift `d` (bytes
  added minus bytes removed so far): a region with an edit becomes
  `start + d .. start + d + new_len`, direction kept; one without
  moves by `d`. O(regions), no walk over the patch. Then merged if
  two now share a point (two touching selections both emptied).

The const is known per op type, so each op still compiles to one loop
with no branch in it (the lesson of ADR 23).

The closure runs while the edits are collected, before anything
changes: a closure that panics leaves text, history and selection as
they were.

## What it doesn't do

- **Edits outside the region** (auto-indent the next line, close a
  bracket after the cursor): a motion first, then the edit, as
  Backspace is.
- **Several edits in one region.** Indenting 1000 selected lines
  replaces all of them: the patch holds the new text and the inverse
  the old, where 1000 inserts of 4 spaces would hold 4000 bytes. Fine
  for what an editor selects by hand; if it shows in memory, a later
  `edits_with` (several ranges per region) or trimming the common
  prefix and suffix of old and new text (which shrinks the edit, not
  the region) can come after.
- **`insert_at(side, s)` and `wrap(a, b)`**, from the plan's list,
  stay separate ops: each is one small edit at a known place, and as
  their own types they need no closure and no allocation. `wrap` is
  *two* edits (before and after the region), so it waits for the
  several-edits case or becomes `edit_with` with `format!`.

## Open questions

1. **Name.** `edit_with` (the plan's escape-hatch family:
   `motion(|…|)`, `select_with`, `edit_with`) or `replace_with` (what
   it does to the region). Proposed: `edit_with`.
2. **`Site`'s name.** `Site`, `At`, `Target`. Proposed: `Site`, and
   the same type for `select_with` later.
3. **The landing rule** as above, or a choice on the op
   (`.selects_new_text()`)? Proposed: the rule, with `collapse` for
   the rest; one behaviour to learn.
4. **`insert` landing as `edit_with` does?** No: `insert` is typing,
   and typing over a selection leaves a cursor in every editor.

## Steps, once agreed

1. `PieceTree::text_in(range) -> Cow<str>`: the borrowed-or-joined
   read out of `line(n)`, so `line` and `Site::selected` share it.
2. `Site`, `EditWith`, `edit_with`, with the landing rule; tests
   against the gallery (paste with matching and other counts, case,
   surround, numbering, comment toggle), undo and redo included, and
   the property test of edit ops.
3. A benchmark row: paste at 1, 10, 100, 1000 cursors, against
   `insert` of the same text.
4. This sketch into [commands](commands.md), the file gone.
