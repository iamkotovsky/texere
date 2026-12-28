# References

- VS Code, "Text Buffer Reimplementation" (2018) — piece tree with
  line-start caching.
- Charles Crowley, "Data Structures for Text Sequences" (1998).
- Helix `helix-core/src/transaction.rs` — ChangeSet / Transaction.
- CodeMirror 6 `@codemirror/state` — ChangeSet and position mapping.
- Zed — selections with a goal (`SelectionGoal`), snapping (`clip`),
  text separate from editors.
- ropey, crop — rope baselines; josephg/editing-traces — real editing
  sessions for benchmarks.
