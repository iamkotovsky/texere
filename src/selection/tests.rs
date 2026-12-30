use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::change::Edit;
use crate::text::PieceTree;
use crate::testing::{char_boundaries, make_edits, raw_edits, text, touches_a_delete};

mod goal;
mod props;
mod selection;
mod set;
mod set_map;
mod typing;

// Helpers shared by the test files.

const DOC: &str = "hello world";

fn sel(anchor: usize, head: usize) -> Selection {
    Selection::new(anchor, head)
}

fn cursor(pos: usize) -> Selection {
    Selection::cursor(pos)
}

/// `SelectionSet::new` with the first selection as the primary.
fn set(selections: &[Selection]) -> SelectionSet {
    SelectionSet::new(selections[0], selections[1..].iter().copied())
}

/// `selection` mapped through the patch of `edits` on `doc`.
fn mapped(doc: &str, selection: Selection, edits: &[(std::ops::Range<usize>, &'static str)]) -> Option<Selection> {
    let edits = edits.iter().map(|(range, text)| Edit::new(range.clone(), *text));
    selection.map(&Patch::from_edits(doc, edits).unwrap())
}

/// Typing `text` at every selection, as edits: each selection's text
/// replaced, `text` inserted at each cursor.
fn typing<'a>(set: &SelectionSet, text: &'a str) -> Vec<Edit<'a>> {
    set.iter().map(|s| Edit::new(s.range(), text)).collect()
}

/// One keystroke, as the `insert` command makes it: the set's edits
/// become a patch, the text applies it, the set maps through it.
fn type_text(tree: &mut PieceTree, set: &SelectionSet, text: &str) -> SelectionSet {
    let patch = Patch::from_edits(&*tree, typing(set, text)).unwrap();
    tree.apply(&patch).unwrap();
    set.map(&patch).unwrap()
}

/// A random document and selections on its char boundaries, the first
/// one primary.
fn doc_and_selections() -> impl Strategy<Value = (String, Vec<Selection>)> {
    (text(20), prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..8)).prop_map(
        |(doc, picks)| {
            let boundaries = char_boundaries(&doc);
            let selections = picks
                .iter()
                .map(|(a, h, is_cursor)| {
                    let anchor = *a.get(&boundaries);
                    let head = if *is_cursor { anchor } else { *h.get(&boundaries) };
                    Selection::new(anchor, head)
                })
                .collect();
            (doc, selections)
        },
    )
}
