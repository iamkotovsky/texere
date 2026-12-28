//! Commands: descriptions of what to do to every selection, run with
//! [`Document::run`](crate::document::Document::run). See
//! `docs/design/commands.md` for the whole design; this is its first
//! part, motions that move cursors.
//!
//! Building a command does nothing yet, as building an iterator chain
//! does nothing: `run` consumes it, the way `collect` consumes an
//! iterator.
//!
//! ```
//! use texere::command::{go, Right};
//! use texere::document::Document;
//!
//! let mut doc = Document::from_str("let x = 1;");
//! doc.run(go(Right).until('='));       // to just before the '='
//! assert_eq!(doc.selections().primary().head, 6);
//! ```

mod motion;

pub use motion::{
    go, Action, AddRule, By, Chain, Direction, Down, Extend, Go, Heading, Implicit, Left, LineEnd,
    LineRule, LineStart, Move, On, Over, Pattern, Right, Rule, ScanHeading, Select, Side, TextEnd,
    TextStart, Through, Travel, Until, Up,
};
pub use motion::Side::{Anchor, End, Start};

use crate::selection::SelectionSet;
use crate::text::PieceTree;

/// Something [`Document::run`](crate::document::Document::run) can run:
/// every builder of this module (`go(Right)`, `go(Left).over(…)`), and a
/// reference to one, to run a stored command without moving it out.
///
/// Sealed for now: implemented by texere's builders only. The engine's
/// state ([`Run`]) is not settled yet; editors make their own commands
/// by combining the builders.
pub trait Command: sealed::Sealed {
    /// Do the command's work on the document's state. Not generic, so a
    /// command can later be boxed (`Box<dyn Command>`): the per-char
    /// loops are compiled inside each concrete type.
    #[doc(hidden)]
    fn run(&self, cx: &mut Run<'_>);
}

impl<C: Command + ?Sized> sealed::Sealed for &C {}

impl<C: Command + ?Sized> Command for &C {
    fn run(&self, cx: &mut Run<'_>) {
        (**self).run(cx);
    }
}

/// The document's state while a command runs: what the ops read and
/// change. Only the engine makes one.
#[derive(Debug)]
pub struct Run<'a> {
    pub(crate) text: &'a PieceTree,
    pub(crate) selections: &'a mut SelectionSet,
}

/// Keeps [`Command`] and the motion traits implemented only here.
mod sealed {
    pub trait Sealed {}
}

#[cfg(test)]
mod tests;
