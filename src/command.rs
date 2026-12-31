//! Commands: descriptions of what to do to every region of a selection,
//! run with
//! [`Document::run`](crate::document::Document::run). See
//! `docs/design/commands.md` for the whole design: motions that move
//! cursors, modifiers around them, and edit ops that change the text.
//!
//! Building a command does nothing yet, as building an iterator chain
//! does nothing: `run` consumes it, the way `collect` consumes an
//! iterator.
//!
//! ```
//! use texere::command::{go, Right};
//! use texere::document::Document;
//! use texere::selection::Selection;
//!
//! let mut doc = Document::from_str("let x = 1;");
//! let mut caret = doc.track(Selection::cursor(0)).unwrap();
//! doc.run(&mut caret, go(Right).until('=')).unwrap(); // to just before the '='
//! assert_eq!(doc.current(&mut caret).unwrap().primary().head, 6);
//! ```

mod edit;
mod modifier;
mod motion;
mod ops;

pub use motion::{
    go, Action, AddRule, By, Chain, Direction, Down, Extend, Go, Heading, Implicit, Left, LineEnd,
    LineRule, LineStart, Move, On, OrEnd, Over, Pattern, Repeat, Right, Rule, ScanHeading, Select, Side,
    Steps, TextEnd, TextStart, Through, Travel, Until, Up,
};
pub use motion::Side::{Anchor, End, Head, Start};
pub use edit::{delete, insert, Delete, EditOp, Insert};
pub use modifier::{is_cursor, is_selection, Fallback, Guard, Times, When};
pub use ops::{collapse, Collapse, Stay};

use crate::history::Transaction;
use crate::selection::{Region, Selection};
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

    /// Whether the command can change the text. [`then`](Self::then)
    /// asks its second part: if that edits, the engine keeps a copy of
    /// the selection before the first op, for the undo step; if not, ops
    /// change the selection in place and nothing is copied. Asked inside
    /// the concrete type, so it is a constant, not a call. Required, not
    /// defaulted: a command that edits and says otherwise would undo to
    /// the wrong selection.
    #[doc(hidden)]
    fn edits(&self) -> bool;

    /// This command, then `next` on the text and the selection it left: one
    /// command, one undo step. vim `dw` is a motion then a delete, an
    /// auto-pair an insert then a motion.
    ///
    /// ```
    /// use texere::command::prelude::*;
    /// use texere::document::Document;
    /// use texere::selection::Selection;
    ///
    /// let mut doc = Document::from_str("");
    /// let mut caret = doc.track(Selection::cursor(0)).unwrap();
    /// doc.run(&mut caret, insert("()").then(go(Left))).unwrap();
    /// assert_eq!(doc.text().to_string(), "()");
    /// assert_eq!(doc.current(&mut caret).unwrap().primary().head, 1); // between them
    /// ```
    fn then<B: Command>(self, next: B) -> Then<Self, B>
    where
        Self: Sized,
    {
        Then(self, next)
    }

    /// This command, as a new undo step (`Step::New`, what every command
    /// is without this) or joined to the last one (`Step::Join`): vim
    /// joins every key of an insert session, until `Esc`.
    ///
    /// History refuses a join that makes no sense and records a new step
    /// instead: after an undo, when the selection moved in between (the
    /// last step didn't end where this one starts), or when the last step
    /// ends at the save point. A command that doesn't change the text
    /// records nothing either way. The outermost `.step` wins.
    ///
    /// ```
    /// use texere::command::prelude::*;
    /// use texere::document::Document;
    /// use texere::selection::Selection;
    ///
    /// let mut doc = Document::from_str("");
    /// let mut caret = doc.track(Selection::cursor(0)).unwrap();
    /// doc.run(&mut caret, insert("h")).unwrap();      // `i`, then the first key
    /// doc.run(&mut caret, insert("i").step(Step::Join)).unwrap();
    /// doc.run(&mut caret, insert("!").step(Step::Join)).unwrap();
    /// doc.undo(&mut caret).unwrap();                 // `Esc`, `u`: all of it
    /// assert_eq!(doc.text().to_string(), "");
    /// ```
    fn step(self, step: Step) -> WithStep<Self>
    where
        Self: Sized,
    {
        WithStep(self, step)
    }
}

impl<C: Command + ?Sized> sealed::Sealed for &C {}

impl<C: Command + ?Sized> Command for &C {
    fn edits(&self) -> bool {
        (**self).edits()
    }

    fn run(&self, cx: &mut Run<'_>) {
        (**self).run(cx);
    }
}

/// An op on one region at a time: a motion, `collapse(…)`, and the
/// modifiers around them. It works on each region alone, so a whole
/// op, however nested, is one pass over the regions, merged once at
/// the end.
///
/// The modifiers are provided methods, as `map` and `filter` are on
/// `Iterator`: import this trait to use them (`use
/// texere::command::SelectionOp`).
///
/// ```
/// use texere::command::{collapse, go, is_cursor, Left, SelectionOp, Start};
/// use texere::document::Document;
/// use texere::selection::Selection;
///
/// // The CUA left arrow: a cursor moves, a selection collapses to its start.
/// let left = go(Left).when(is_cursor).otherwise(collapse(Start));
/// let mut doc = Document::from_str("hello");
/// let mut caret = doc.track(Selection::new(1, 4)).unwrap();
/// doc.run(&mut caret, &left).unwrap();
/// assert_eq!(doc.current(&mut caret).unwrap(), &Selection::cursor(1));
/// doc.run(&mut caret, &left).unwrap();
/// assert_eq!(doc.current(&mut caret).unwrap(), &Selection::cursor(0));
/// ```
pub trait SelectionOp: Command {
    /// The region this op makes of `region` in `text`.
    #[doc(hidden)]
    fn apply(&self, text: &PieceTree, region: Region) -> Region;

    /// This op where `guard` holds, checked on each region before it
    /// runs; the other regions stay as they are, unless
    /// [`otherwise`](When::otherwise) gives them an op of their own.
    fn when<G: Guard>(self, guard: G) -> When<Self, G>
    where
        Self: Sized,
    {
        When::new(self, guard)
    }

    /// This op; and wherever it left a region unchanged (the same
    /// anchor and head: the goal column doesn't count), `fallback`.
    fn fallback<B: SelectionOp>(self, fallback: B) -> Fallback<Self, B>
    where
        Self: Sized,
    {
        Fallback::new(self, fallback)
    }

    /// This op `n` times on each region, each time on the last
    /// result. For a motion, [`repeat`](Go::repeat) repeats inside it.
    fn times(self, n: usize) -> Times<Self>
    where
        Self: Sized,
    {
        Times::new(self, n)
    }
}

/// Whether a command's change is an undo step of its own or joins the
/// last one: see [`Command::step`]. The caller decides what *should* be
/// one step, history what *can* be (ADR 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// A new undo step: the default.
    #[default]
    New,
    /// Part of the last step, if history can join it.
    Join,
}

/// See [`Command::step`]: `0`, recorded as `1` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WithStep<C>(pub C, pub Step);

impl<C: Command> sealed::Sealed for WithStep<C> {}

impl<C: Command> Command for WithStep<C> {
    fn edits(&self) -> bool {
        self.0.edits()
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        self.0.run(cx);
        cx.join = self.1; // after the inner command: the outer one wins
    }
}

/// See [`Command::then`]: `0`, then `1`. Two passes even if both are
/// selection ops, merged in between: each sees what the other left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Then<A, B>(pub A, pub B);

impl<A: Command, B: Command> sealed::Sealed for Then<A, B> {}

impl<A: Command, B: Command> Command for Then<A, B> {
    fn edits(&self) -> bool {
        self.0.edits() || self.1.edits()
    }

    #[inline]
    fn run(&self, cx: &mut Run<'_>) {
        // An edit after an op needs the selection from before that op,
        // for the undo step. Known from the types: no call at run time.
        cx.keep_before |= self.1.edits();
        self.0.run(cx);
        self.1.run(cx);
    }
}

/// `Command::run` for a selection op: `apply` on every region, then
/// merge once.
///
/// Never inlined, so each op's loop is compiled once, as a function of
/// its own: a static call and a `dyn Command` call reach the same code,
/// and the op's whole nest, called only here, inlines into it. Inlined
/// into its callers instead, the loop was as fast as the program around
/// it let it be: 5–11% apart from one program to another (see "The
/// loop as a boundary" in docs/benchmarks.md). The call costs once per
/// op, not per region.
#[inline(never)]
fn run_each<O: SelectionOp + ?Sized>(op: &O, cx: &mut Run<'_>) {
    let text: &PieceTree = cx.text;
    // The selection the command started with, for its undo step: only
    // if an edit may follow, and only once, before the first op.
    if cx.keep_before && cx.before.is_none() && cx.step.is_none() {
        cx.before = Some(cx.selection.clone());
    }
    // In place, and the op called here only (see `transform_in_place`).
    cx.selection.transform_in_place(|s| op.apply(text, s));
}

/// The document's state while a command runs: what the ops read and
/// change. Only the engine makes one.
#[derive(Debug)]
pub struct Run<'a> {
    pub(crate) text: &'a mut PieceTree,
    pub(crate) selection: &'a mut Selection,
    /// The command's change so far, one undo step: `None` until an edit
    /// op changes the text. The document records it when the command
    /// ends.
    pub(crate) step: Option<Transaction>,
    /// The selection the command started with, once an op replaced it
    /// (`None`: it is still `selection`): what undo goes back to.
    pub(crate) before: Option<Selection>,
    /// Whether to keep `before` at all: an edit follows an op
    /// ([`Command::edits`], set by `Then`).
    pub(crate) keep_before: bool,
    /// How the step is to be recorded ([`Command::step`]).
    pub(crate) join: Step,
}

/// The builders and both traits, for one `use` in a keymap:
/// `use texere::command::prelude::*`.
pub mod prelude {
    pub use super::{
        collapse, delete, go, insert, is_cursor, is_selection, Anchor, Command, Down, End, Head,
        Left, LineEnd, LineStart, Right, SelectionOp, Start, Stay, Step, TextEnd, TextStart, Up,
    };
}

/// Keeps [`Command`] and the motion traits implemented only here.
mod sealed {
    pub trait Sealed {}
}

#[cfg(test)]
mod tests;
