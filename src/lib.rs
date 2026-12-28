//! texere — the core of a text editor: text storage, edits, selections
//! and history.
//!
//! The name is Latin for "to weave", the root of the word *text*: a
//! document here is woven together from pieces of text.
//!
//! Layers (see `docs/architecture.md`):
//!
//! - [`change`]: `Patch`, one step from a document version to the next; the
//!   common currency between all other layers.
//! - [`text`]: piece tree text storage with byte and line-break metrics.
//! - [`selection`]: multi-cursor selections, mapped through changes.
//! - [`history`]: undo/redo transactions.
//! - [`command`]: descriptions of what to do to every selection (motions),
//!   run with `Document::run`.
//! - [`document`]: text + selections + history, the editor-facing API.

pub mod change;
pub mod command;
pub mod document;
pub mod history;
pub mod selection;
pub mod text;

#[cfg(test)]
mod testing;
