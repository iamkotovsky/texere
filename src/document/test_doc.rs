//! A document with one view, for tests: the vocabulary of the days when
//! the document held the selection, on top of a tracked selection.

use std::ops::{Deref, DerefMut};

use super::{Document, Tracked};
use crate::change::Patch;
use crate::command::Command;
use crate::selection::{Region, Selection};

/// A [`Document`] and one tracked [`Selection`], edited only through
/// it, so the set is always current. Derefs to the document for
/// everything else.
#[derive(Debug)]
pub(crate) struct TestDoc {
    doc: Document,
    view: Tracked,
}

impl TestDoc {
    /// `text` with a cursor at 0.
    pub(crate) fn from_str(text: &str) -> Self {
        let doc = Document::from_str(text);
        let view = doc.track(Selection::default()).expect("0 is in every text");
        Self { doc, view }
    }

    pub(crate) fn new() -> Self {
        Self::from_str("")
    }

    /// The view's selection.
    pub(crate) fn selection(&self) -> &Selection {
        debug_assert_eq!(self.view.version, self.doc.version(), "the view is edited only here");
        &self.view.selection
    }

    /// Replace the view's selection, snapped to valid positions.
    pub(crate) fn set_selection(&mut self, selection: Selection) {
        self.view = self.doc.track(self.doc.snap(selection)).expect("snapped");
    }

    /// Add a cursor at `pos` (snapped), the new primary.
    pub(crate) fn add_cursor(&mut self, pos: usize) {
        let mut selection = self.selection().clone();
        selection.add(self.doc.snap(Selection::single(Region::cursor(pos))).primary());
        self.set_selection(selection);
    }

    /// Run `command` on the view; its patch if the text changed.
    pub(crate) fn run(&mut self, command: impl Command) -> Option<&Patch> {
        let changed = self.doc.run(&mut self.view, command).expect("the view is current");
        changed.then(|| self.doc.last_patch().expect("just applied"))
    }

    pub(crate) fn undo(&mut self) -> Option<&Patch> {
        let changed = self.doc.undo(&mut self.view).expect("the view is this document's");
        changed.then(|| self.doc.last_patch().expect("just applied"))
    }

    pub(crate) fn redo(&mut self) -> Option<&Patch> {
        let changed = self.doc.redo(&mut self.view).expect("the view is this document's");
        changed.then(|| self.doc.last_patch().expect("just applied"))
    }
}

impl Deref for TestDoc {
    type Target = Document;

    fn deref(&self) -> &Document {
        &self.doc
    }
}

impl DerefMut for TestDoc {
    fn deref_mut(&mut self) -> &mut Document {
        &mut self.doc
    }
}
