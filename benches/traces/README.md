# Editing traces

Recordings of real people editing documents, keystroke by keystroke, used
by `benches/traces.rs` to replay realistic editing on each text structure.

Each file is gzipped JSON:

```text
{ "startContent": "", "endContent": "…",
  "txns": [ { "patches": [[position, deleted, "inserted"], …] }, … ] }
```

Positions and lengths count Unicode code points. These are the
`ascii_only` variants, where every non-ASCII character was replaced with
`_`, so code points and bytes are the same. Patches inside one
transaction come in descending position order and apply one after
another.

| file | recorded | edits | final length |
|---|---|---|---|
| `automerge-paper.json.gz` | writing a LaTeX paper (Martin Kleppmann) | 259,778 | 104,852 |
| `seph-blog1.json.gz` | writing a blog post in markdown (Joseph Gentle) | 137,993 | 56,769 |
| `rustcode.json.gz` | editing a Rust source file in VS Code (Joseph Gentle) | 40,173 | 65,218 |
| `sveltecomponent.json.gz` | editing a Svelte component in VS Code (Joseph Gentle) | 19,749 | 18,451 |
| `friendsforever_flat.json.gz` | two people typing at once, linearized | 26,078 | 21,362 |
| `clownschool_flat.json.gz` | two people typing at once, linearized | 23,182 | 21,148 |

## Source and license

Copied unchanged from the `sequential_traces/ascii_only/` directory of
[josephg/editing-traces](https://github.com/josephg/editing-traces).

- `automerge-paper`: prepared by Martin Kleppmann for
  [automerge-perf](https://github.com/automerge/automerge-perf), from the
  writing of [this paper](https://arxiv.org/abs/1608.03960).
- All other traces: recorded and published by Joseph Gentle.
- The `ascii_only` variants were made by Joseph Gentle.

All of them are provided under the
[Creative Commons Attribution 4.0 International](https://creativecommons.org/licenses/by/4.0/)
license (CC BY 4.0). They are not part of the published crate.
