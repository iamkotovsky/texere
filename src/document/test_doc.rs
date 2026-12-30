//! A document with one view, for tests: the vocabulary of the days when
//! the document held the selections, on top of tracked selections.

use std::ops::{Deref, DerefMut};

use super::{Document, Tracked};
use crate::change::Patch;
use crate::command::Command;
use crate::selection::{Selection, SelectionSet};

/// A [`Document`] and one tracked [`SelectionSet`], edited only through
/// it, so the set is always current. Derefs to the document for
/// everything else.
#[derive(Debug)]
pub(crate) struct TestDoc {
    doc: Document,
    view: Tracked<SelectionSet>,
}

impl TestDoc {
    /// `text` with a cursor at 0.
    pub(crate) fn from_str(text: &str) -> Self {
        let doc = Document::from_str(text);
        let view = doc.track(SelectionSet::default()).expect("0 is in every text");
        Self { doc, view }
    }

    pub(crate) fn new() -> Self {
        Self::from_str("")
    }

    /// The view's selections, in document order.
    pub(crate) fn selections(&self) -> &SelectionSet {
        debug_assert_eq!(self.view.version, self.doc.version(), "the view is edited only here");
        &self.view.value
    }

    /// Replace the view's selections, snapped to valid positions.
    pub(crate) fn set_selections(&mut self, selections: SelectionSet) {
        self.view = self.doc.track(self.doc.snap(selections)).expect("snapped");
    }

    /// Add a cursor at `pos` (snapped), the new primary.
    pub(crate) fn add_cursor(&mut self, pos: usize) {
        let mut selections = self.selections().clone();
        selections.add(self.doc.snap(Selection::cursor(pos)));
        self.set_selections(selections);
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
