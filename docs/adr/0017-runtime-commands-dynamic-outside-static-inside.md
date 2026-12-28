# 17. Runtime commands: dynamic outside, static inside

Status: Accepted (not implemented yet). Date: 2026-12-28.

## Context
Much of what users type is composed at runtime: vim's `d3w` is an
operator, a count and a motion. A `match` on keys returns a different
builder type per arm, which a static API can't express directly.

## Decision
- What's typed is mostly values: counts and chars are runtime
  arguments to static builders (`repeat(n)`, `through(c)`), at no cost.
- Choosing between motions or operators uses type erasure, `.boxed()`,
  as `Box<dyn Iterator>` does; a boxed motion is still a motion, so the
  builder methods keep working on it.
- The per-char loop always lives inside a concrete rule; patterns are
  concrete types or a small enum, never `Box<dyn Fn(char) -> bool>`.
- Later, for commands defined outside Rust: an interpreted data form
  implementing the same traits.

## Alternatives
- Every combination as a static type: hundreds of monomorphized copies
  for nothing.
- Only an interpreted enum: a `match` per char, and no compile-time
  checking for commands written in Rust.

## Consequences
- Costs land per keystroke (a few allocations) and per selection (one
  virtual call); per char, nothing. A seek alone is 100–200 ns.
- Checked by a static vs boxed benchmark within the usual budget.
- See [commands](../design/commands.md#commands-built-at-runtime-a-vim-parser-keymaps).
