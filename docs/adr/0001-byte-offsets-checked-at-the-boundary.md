# 1. Byte offsets, checked once at the boundary

Status: Accepted. Date: 2026-12-19.

## Context
Every unit has positions "inside a symbol": bytes inside a char, chars
inside a grapheme, UTF-16 units inside a surrogate pair. Switching
units doesn't remove the problem of invalid positions, it only moves
it. Meanwhile Rust strings, `regex` and tree-sitter all speak bytes.

## Decision
All core positions are byte offsets into UTF-8 text. Positions are
split by origin:

- **from outside** (LSP, clicks, plugins) they may be wrong: checked
  once at the boundary, `Result<_, PositionError>`, or snapped with
  `clip(offset, Bias)` when they're imprecise rather than wrong;
- **made by the library** (movement, mapping, search) they are valid by
  construction and never fail.

## Alternatives
- Char offsets: still need checks for graphemes, and every lookup
  would convert to bytes anyway.
- UTF-16 (as VS Code and LSP): the same problem with surrogates, and
  conversions on every access from Rust.

## Consequences
- Checks happen once, not on every operation inside the library.
- Char, UTF-16 and display columns are conversions, computed by
  scanning one line (phase "Conversions").
- See [text](../design/text.md#units).
