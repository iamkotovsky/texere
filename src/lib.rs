//! edbuff — an editor buffer framework.
//!
//! Layers (see `PLAN.md`):
//!
//! - [`change`]: `Changes`, the description of one document edit; the
//!   common currency between all other layers.
//! - [`text`]: piece tree text storage with byte and line-break metrics.
//! - [`selection`]: multi-cursor selections, mapped through changes.
//! - [`history`]: undo/redo transactions.
//! - [`document`]: text + selections + history, the editor-facing API.

pub mod change;
pub mod document;
pub mod history;
pub mod selection;
pub mod text;

#[cfg(test)]
mod test_util;
