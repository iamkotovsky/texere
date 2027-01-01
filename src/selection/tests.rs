use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::change::Edit;
use crate::text::PieceTree;
use crate::testing::{char_boundaries, make_edits, raw_edits, text, touches_a_delete};

mod goal;
mod props;
mod region;
mod regions;
mod regions_map;
mod typing;

// Helpers shared by the test files.

const DOC: &str = "hello world";

fn sel(anchor: usize, head: usize) -> Region {
    Region::new(anchor, head)
}

fn cursor(pos: usize) -> Region {
    Region::cursor(pos)
}

/// `Regions::from_regions` with the first region as the primary.
fn many(regions: &[Region]) -> Regions {
    Regions::from_regions(regions[0], regions[1..].iter().copied())
}

/// `region` mapped through the patch of `edits` on `doc`.
fn mapped(doc: &str, region: Region, edits: &[(std::ops::Range<usize>, &'static str)]) -> Option<Region> {
    let edits = edits.iter().map(|(range, text)| Edit::new(range.clone(), *text));
    region.map(&Patch::from_edits(doc, edits).unwrap())
}

/// Typing `text` at every region, as edits: each region's text
/// replaced, `text` inserted at each cursor.
fn typing<'a>(set: &Regions, text: &'a str) -> Vec<Edit<'a>> {
    set.iter().map(|s| Edit::new(s.range(), text)).collect()
}

/// One keystroke, as the `insert` command makes it: the regions' edits
/// become a patch, the text applies it, the regions map through it.
fn type_text(tree: &mut PieceTree, set: &Regions, text: &str) -> Regions {
    let patch = Patch::from_edits(&*tree, typing(set, text)).unwrap();
    tree.apply(&patch).unwrap();
    set.map(&patch).unwrap()
}

/// A random document and regions on its char boundaries, the first
/// one primary.
fn doc_and_regions() -> impl Strategy<Value = (String, Vec<Region>)> {
    (text(20), prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..8)).prop_map(
        |(doc, picks)| {
            let boundaries = char_boundaries(&doc);
            let regions = picks
                .iter()
                .map(|(a, h, is_cursor)| {
                    let anchor = *a.get(&boundaries);
                    let head = if *is_cursor { anchor } else { *h.get(&boundaries) };
                    Region::new(anchor, head)
                })
                .collect();
            (doc, regions)
        },
    )
}
