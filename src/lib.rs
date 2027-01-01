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
//! - [`selection`]: `Regions`, one or more `Region`s: the geometry of a
//!   selection, mapped through changes.
//! - [`history`]: undo/redo transactions.
//! - [`command`]: descriptions of what to do to every region (motions),
//!   run with `Document::run`.
//! - [`document`]: text, history and the change log, and the
//!   `Selection`s it keeps valid: the editor-facing API.
//!
//! The types an editor uses most are at the root, and [`prelude`] has
//! them with every command builder, for one `use` in a keymap:
//!
//! ```
//! use texere::prelude::*;
//!
//! let mut doc = Document::from_str("hello world");
//! let mut caret = doc.cursor(0)?;
//! doc.run(&mut caret, go(Right).until(' '))?;
//! doc.run(&mut caret, insert(","))?;
//! assert_eq!(doc.text().to_string(), "hello, world");
//! assert_eq!(doc.current(&mut caret)?, &Regions::cursor(6));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Errors and panics
//!
//! What correct code can meet is a `Result`: a position from outside
//! that doesn't fit the text, a selection too far behind the change
//! log, a patch made for another version. texere panics only on a bug
//! of its own (a broken internal invariant), never on input, so no
//! function has a `# Panics` section (ADR 4, "Errors" in
//! `docs/architecture.md`).

#![warn(missing_docs)]

pub mod change;
pub mod command;
pub mod document;
pub mod history;
pub mod selection;
pub mod text;

pub use document::{Document, Selection};
pub use selection::{Region, Regions};

/// Everything a keymap needs in one `use texere::prelude::*`: the
/// command builders ([`command::prelude`]), [`Document`], [`Selection`],
/// [`Regions`] and [`Region`].
pub mod prelude {
    pub use crate::command::prelude::*;
    pub use crate::{Document, Region, Regions, Selection};
}

// Compile and run the README's example with the doc tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExample;

#[cfg(test)]
mod testing;
