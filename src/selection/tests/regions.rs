//! `Regions`: sorted, merged where regions meet, one primary.

use super::*;

#[test]
fn a_single_selection() {
    let single = Regions::single(sel(2, 5));
    assert_eq!(single.as_slice(), [sel(2, 5)]);
    assert_eq!((single.primary(), single.primary_index(), single.len()), (sel(2, 5), 0, 1));
    assert_eq!(many(&[sel(2, 5)]), single);
}

#[test]
fn a_cursor_and_a_range_are_selections_of_one_region() {
    assert_eq!(Regions::cursor(3), Regions::single(cursor(3)));
    assert_eq!(Regions::new(2, 5), Regions::single(sel(2, 5)));
    assert_eq!(Regions::new(5, 2).primary(), sel(5, 2)); // the direction is kept
}

#[test]
fn regions_are_sorted_and_the_primary_follows() {
    let set = many(&[cursor(9), cursor(1), sel(5, 3)]);
    assert_eq!(set.as_slice(), [cursor(1), sel(5, 3), cursor(9)]);
    assert_eq!((set.primary(), set.primary_index()), (cursor(9), 2));
}

#[test]
fn cursors_at_the_same_place_merge() {
    assert_eq!(many(&[cursor(2), cursor(2)]).as_slice(), [cursor(2)]);
}

#[test]
fn overlapping_regions_merge_into_their_union() {
    assert_eq!(many(&[sel(2, 7), sel(4, 9)]).as_slice(), [sel(2, 9)]);
    assert_eq!(many(&[sel(2, 9), sel(4, 5)]).as_slice(), [sel(2, 9)]); // contained
}

#[test]
fn a_cursor_inside_or_at_an_edge_disappears() {
    assert_eq!(many(&[sel(2, 5), cursor(4)]).as_slice(), [sel(2, 5)]);
    assert_eq!(many(&[sel(2, 5), cursor(5)]).as_slice(), [sel(2, 5)]);
    assert_eq!(many(&[sel(5, 2), cursor(2)]).as_slice(), [sel(5, 2)]); // keeps its direction
}

#[test]
fn touching_regions_stay_apart() {
    assert_eq!(many(&[sel(2, 5), sel(5, 8)]).as_slice(), [sel(2, 5), sel(5, 8)]);
}

#[test]
fn merges_chain() {
    // 2..4 overlaps 3..6, and the result overlaps 5..8.
    assert_eq!(many(&[sel(5, 8), sel(2, 4), sel(3, 6)]).as_slice(), [sel(2, 8)]);
}

#[test]
fn a_merge_keeps_the_primary() {
    let merged = many(&[cursor(4), sel(2, 5), cursor(9)]);
    assert_eq!(merged.as_slice(), [sel(2, 5), cursor(9)]);
    assert_eq!(merged.primary(), sel(2, 5)); // the primary cursor merged into it
}

#[test]
fn a_merged_region_points_like_the_first_one() {
    assert_eq!(many(&[sel(7, 2), sel(4, 9)]).as_slice(), [sel(9, 2)]);
    assert_eq!(many(&[sel(2, 7), sel(9, 4)]).as_slice(), [sel(2, 9)]);
}

#[test]
fn transform_changes_every_region_and_merges_again() {
    // Every cursor one to the right; 1 and 2 had been apart, 2 and 3 meet.
    let cursors = many(&[cursor(3), cursor(1), cursor(2)]);
    let moved = cursors.transform(|s| Region::cursor((s.head + 1).min(3)));
    assert_eq!(moved.as_slice(), [cursor(2), cursor(3)]);
    assert_eq!(moved.primary(), cursor(3)); // cursor(3) stayed, merged with the one from 2
}

#[test]
fn regions_iterate_by_reference_in_document_order() {
    let set = many(&[cursor(4), cursor(1), sel(6, 8)]);
    let mut heads = Vec::new();
    for s in &set {
        heads.push(s.head);
    }
    assert_eq!(heads, [1, 4, 8]);
}
