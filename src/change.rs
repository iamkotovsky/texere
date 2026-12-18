//! Changes to a document.
//!
//! A `ChangeSet` turns one document version into the next. It is built
//! from an edit list (sorted, non-overlapping `(range in old document,
//! replacement)`) and stored as a `Retain` / `Delete` / `Insert`
//! operation sequence covering the whole document.
