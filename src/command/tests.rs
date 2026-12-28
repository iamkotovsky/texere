use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::document::Document;
use crate::selection::{Selection, SelectionSet};
use crate::testing::{char_boundaries, text};

mod action;
mod edit;
mod line;
mod modifier;
mod motion;
mod repeat;
mod step;
mod target;
mod then;

/// A document holding `text` with cursors at `cursors`, the first primary.
fn doc_with(text: &str, cursors: &[usize]) -> Document {
    let mut doc = Document::from_str(text);
    let mut cursors = cursors.iter().map(|&c| Selection::cursor(c));
    doc.set_selections(SelectionSet::new(cursors.next().unwrap(), cursors));
    doc
}

/// The heads of the document's selections, in order.
fn heads(doc: &Document) -> Vec<usize> {
    doc.selections().iter().map(|s| s.head).collect()
}

/// Run `command` on `text` with a cursor at `at`; where it ended.
fn after(text: &str, at: usize, command: impl Command) -> usize {
    let mut doc = doc_with(text, &[at]);
    doc.run(command);
    heads(&doc)[0]
}

/// A rule picked at runtime, for the property test: the same rules the
/// builders make, applied one after the other, as `Chain` does.
#[derive(Debug, Clone, Copy)]
enum AnyRule {
    By(usize),
    OverSpace,
    OverLetters,
    Until(char),
    Through(char),
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic()
}

impl AnyRule {
    fn apply<D: Direction>(self, s: &mut crate::text::Scanner<'_>) -> bool {
        match self {
            AnyRule::By(n) => By(n).apply::<D>(s),
            AnyRule::OverSpace => Over(' ').apply::<D>(s),
            AnyRule::OverLetters => Over(is_letter).apply::<D>(s),
            AnyRule::Until(c) => Until(c).apply::<D>(s),
            AnyRule::Through(c) => Through(c).apply::<D>(s),
        }
    }

    /// The same rule on a list of chars, `at` a char index; `None` if
    /// it fails. Written plainly, as the definition of each rule.
    fn model(self, chars: &[char], at: usize, right: bool) -> Option<usize> {
        let ahead = |i: usize| if right { chars.get(i).copied() } else { i.checked_sub(1).map(|j| chars[j]) };
        let step = |i: usize| if right { i + 1 } else { i - 1 };
        let mut i = at;
        let skip_while = |mut i: usize, f: &dyn Fn(char) -> bool| {
            while ahead(i).is_some_and(f) {
                i = step(i);
            }
            i
        };
        match self {
            AnyRule::By(n) => {
                let room = if right { chars.len() - at } else { at };
                let moved = n.min(room);
                if moved == 0 && n > 0 {
                    return None;
                }
                Some(if right { at + moved } else { at - moved })
            }
            AnyRule::OverSpace => Some(skip_while(i, &|c| c == ' ')),
            AnyRule::OverLetters => Some(skip_while(i, &is_letter)),
            AnyRule::Until(m) | AnyRule::Through(m) => {
                i = skip_while(i, &|c| c != m);
                ahead(i)?; // the end, no match
                Some(if matches!(self, AnyRule::Through(_)) { step(i) } else { i })
            }
        }
    }
}

fn any_rule() -> impl Strategy<Value = AnyRule> {
    let target = prop_oneof![Just(' '), Just('é'), Just('\n'), Just('🦀')];
    prop_oneof![
        (0..4usize).prop_map(AnyRule::By),
        Just(AnyRule::OverSpace),
        Just(AnyRule::OverLetters),
        target.clone().prop_map(AnyRule::Until),
        target.prop_map(AnyRule::Through),
    ]
}

/// Run `command` on `text` with one selection; the selection after it.
fn selection_after(text: &str, selection: Selection, command: impl Command) -> Selection {
    let mut doc = Document::from_str(text);
    doc.set_selections(SelectionSet::single(selection));
    doc.run(command);
    doc.selections().primary()
}

/// The document's selections, in order.
fn selections_of(doc: &Document) -> Vec<Selection> {
    doc.selections().iter().copied().collect()
}
