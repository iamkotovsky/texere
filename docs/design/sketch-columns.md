# Sketch: columns in UTF-16 and chars, and changes in lines and columns

Status: sketch, for review. Once settled it moves into
[text](text.md) and [document](document.md), and this file goes.

## The problem

texere counts in bytes ([ADR 1](../adr/0001-byte-offsets-checked-at-the-boundary.md)):
an offset is a byte, a `Point`'s column is bytes from the line start.
Two consumers an editor must talk to count otherwise:

- **A language server** (LSP) gives and takes positions as a line and
  a column in UTF-16 code units, unless both sides agree on UTF-8 or
  UTF-32 (`positionEncoding`, negotiated when the server starts). `é`
  is 2 bytes and 1 unit; `🦀` is 4 bytes, 2 units, 1 char.
- **tree-sitter** takes byte columns, but like LSP it wants each change
  as lines and columns.

Converting a position is the easy half. The hard half is a *change*:
LSP's incremental sync sends the range each change replaced, in the
text as it was *before* the change, and tree-sitter's `InputEdit` needs
the old end point too. texere keeps patches in the change log, and a
patch doesn't keep what it deleted (`Delete(n)`), while the old text is
gone once the patch is applied. Today an editor could only send the
whole text on every change.

## Part 1: converting positions

A runtime choice of unit, since LSP negotiates it at runtime:

```rust
/// What a column counts.
pub enum Unit {
    Bytes, // tree-sitter; LSP "utf-8"
    Utf16, // LSP's default, "utf-16"
    Chars, // LSP "utf-32"
}

/// A line and a column in some `Unit`, both from 0.
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl PieceTree {
    /// The position of `offset`, its column counted in `unit`.
    pub fn position(&self, offset: usize, unit: Unit) -> Result<Position, PositionError>;
    /// The offset of `position`: exact, or an error (`LineOutOfBounds`,
    /// and two new variants of `PositionError`, `ColumnPastLineEnd` and
    /// `ColumnInsideChar`: half a surrogate pair).
    pub fn offset_of(&self, position: Position, unit: Unit) -> Result<usize, PositionError>;
    /// The offset of `position`, snapped as LSP says: a column past
    /// the end of its line is the line end, a line past the last is
    /// the text end, inside a char is its start.
    pub fn offset_near(&self, position: Position, unit: Unit) -> usize;
}
```

One line is scanned, as the plan has it: find the line (O(log n)),
then count from its start to the column, over `chunks_in`, with an
ASCII fast path (a byte under 0x80 is 1 of every unit). O(log n +
column). A language server's positions are near the cursor and lines
are short; a 1 MB minified line costs a scan of it, the case for
metrics in the tree if it ever matters (node counts of chars and
UTF-16 units, as of line breaks now).

**Line ends.** In texere the `\r` of a `\r\n` is line content (ADR 2),
and it is in tree-sitter too; LSP ends a line at `\n` or `\r\n` and
counts neither. So `position` and `offset_of` count the `\r` as a
column, in every unit: exact both ways everywhere, and a change that
deletes the `\r` of a CRLF still has an old end after its start. Only
`offset_near`, for positions a server sends, takes LSP's view: a column
at or past the line end lands before the `\r`. (An edit a server sends
that ends past the line therefore stops before the `\r`, as the server
meant.) A lone `\r` is a line break for LSP and not for
texere, a non-goal ([ADR 2](../adr/0002-only-newline-breaks-lines.md)):
such a file is out of step with its server.

`Point` stays as it is: it is a `Position` in `Unit::Bytes`, kept for
now and merged or not at an API review.

## Part 2: a change in lines and columns

```rust
/// One edit of a change, in lines and columns: LSP's
/// `TextDocumentContentChangeEvent` and tree-sitter's `InputEdit` both
/// build from it.
pub struct LineEdit<'a> {
    /// The bytes replaced, in the text as it was just before this edit.
    pub range: Range<usize>,
    /// Where they started, and where they ended before the edit.
    pub start: Position,
    pub old_end: Position,
    /// Where the new text ends.
    pub new_end: Position,
    /// The new text.
    pub text: Cow<'a, str>,
}

impl Document {
    /// The edits since `version`, in lines and columns counted in
    /// `unit`, in order: each in the text the edits before it left,
    /// as LSP applies a list of changes and tree-sitter takes edits.
    pub fn line_edits_since(&self, version: Version, unit: Unit)
        -> Result<impl Iterator<Item = LineEdit<'_>>, LogError>;
}
```

An LSP client sends `didChange` with one content change per
`LineEdit` (`start`..`old_end`, `text`); a tree-sitter integration
calls `tree.edit` per `LineEdit` in `Unit::Bytes`. `TooOld` means a
resync: the whole text.

### How, without the old text

**The log keeps the text each patch deleted** (done). When `run`,
`undo` and `redo` push a patch, the step's inverse is at hand, and its
text is exactly what was deleted, in order; the patch's `Delete(n)`s
say how much each edit took. The log keeps that text, counted in its
byte limit. Not the whole inverse: that cost 50 ns a change on one
cursor, cloned or shared through `Arc`, where the text alone costs
nothing when nothing was deleted, as when typing
([benchmarks](../benchmarks.md#the-change-log-keeps-deleted-text-2027-01-01)).

**The edits since `version` come from the current text.** The patches
since `version` compose into one patch `P` (as `changes_since_composed`
does), and their inverses into its inverse: each rebuilt from its
patch and deleted text (`Retain` stays, `Delete(n)` inserts the next
`n` bytes of it, `Insert` deletes), only when asked for. Then for
`P`'s edits in order:

- **The start:** everything before an edit's start is, in the text the
  earlier edits left, the same text as before the same point mapped
  into the *current* text (the earlier edits are in both, the later
  ones touch neither). So `start` is `position` of the mapped start,
  in the current text.
- **The old end:** the start moved over the deleted text, which the
  composed inverse holds: as many lines down as it has `\n`s, and to the column
  of its last line (its length in `unit`) or, with no `\n`, that much
  further along the start's line.
- **The new end:** the same over the new text, which `P` holds.

One line lookup per edit, and scans of the texts involved: nothing
more than converting the positions one by one would cost.

## What it doesn't do

- **Display columns** (tab width, wide chars) and **graphemes**: they
  belong to the goal column and motions, a separate step in the plan.
- **Keep a server in step by itself**: the editor decides when to send
  (after each command, or debounced) and holds the last version sent.
- **Fast columns on huge lines**: a scan until it measurably hurts.

## Open questions

1. **Names.** `Unit` (or `Column`, `Encoding`), `Position` (LSP's word;
   or `LineCol`), `LineEdit`, `line_edits_since`. Proposed as written.
2. **`Unit` a runtime enum, or types** (`position::<Utf16>(…)`)?
   Proposed: the enum; LSP picks the unit at runtime, and the scan
   branches once per chunk, not per char.
3. **Keep every inverse in the log, or only on request**
   (`doc.keep_inverses()`)? Proposed: always; one behaviour, the log is
   bounded anyway, and the inverse is already computed for history.
   *Settled at step 2: always, the deleted text rather than the
   inverse.*
4. **`Point`**: keep beside `Position` for now, or replace it with
   `Position` in `Unit::Bytes` right away? Proposed: keep, and decide at
   the next API review.

## Steps, once agreed

1. (Done.) `Unit`, `Position`, `PieceTree::position`, `offset_of`,
   `offset_near`; tested against a `String` (`encode_utf16`, `chars`),
   CRLF lines and astral chars included, and a property test.
2. (Done.) The log keeps the deleted text; `benches/document.rs`
   typing rows checked.
3. `LineEdit` and `Document::line_edits_since`; a property test that
   applies the edits LSP-style, one by one, to the old text as a
   `String` indexed in UTF-16, and gets the new text.
4. This sketch into [text](text.md) and [document](document.md), the
   file gone.
