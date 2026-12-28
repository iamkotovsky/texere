# 2. Only `\n` breaks lines

Status: Accepted. Date: 2026-12-20.

## Context
Files use `\n` or `\r\n`. In a piece structure, a `\r\n` can be split
across two pieces (the `\r` at the end of one, the `\n` at the start of
the next), which makes counting lines per piece wrong or expensive.

## Decision
Only `\n` is a line break. A `\r` before it is ordinary line content; a
future `line(n)` strips a trailing `\r`. Lone `\r` (classic Mac) is a
non-goal.

## Alternatives
- Treat `\r\n` as one break: every split and join must check its
  neighbours across pieces.
- Normalize to `\n` on load: changes the file the user saves.

## Consequences
- Line counts per buffer and piece are simple (`newlines` offsets,
  `memchr`).
- CRLF files are kept as they are; columns at the end of a CRLF line
  include the `\r` until conversions handle it.
