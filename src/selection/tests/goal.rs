//! The goal column: kept by motions, forgotten by edits and merges.

use super::*;

#[test]
fn a_new_region_has_no_goal() {
    assert_eq!(Region::new(2, 5).goal, None);
    assert_eq!(Region::cursor(5).goal, None);
    let aiming = Region::cursor(5).with_goal(11);
    assert_eq!((aiming.head, aiming.goal), (5, Some(11)));
    assert_ne!(aiming, Region::cursor(5)); // it moves differently
}

#[test]
fn an_edit_forgets_the_goal() {
    let aiming = Region::cursor(5).with_goal(11);
    assert_eq!(mapped(DOC, aiming, &[(0..0, "X")]), Some(Region::cursor(6)));
    assert_eq!(mapped(DOC, aiming, &[]), Some(Region::cursor(5))); // even an empty one
    let set = Selection::from_regions(aiming, [Region::new(7, 9).with_goal(3)]);
    let patch = Patch::from_edits(DOC, [Edit::new(0..0, "X")]).unwrap();
    assert!(set.map(&patch).unwrap().iter().all(|s| s.goal.is_none()));
}

#[test]
fn a_merge_forgets_the_goal_and_the_others_keep_theirs() {
    let set = Selection::from_regions(
        Region::cursor(4).with_goal(10),
        [Region::cursor(4).with_goal(2), Region::cursor(8).with_goal(7)],
    );
    assert_eq!(set.as_slice(), [Region::cursor(4), Region::cursor(8).with_goal(7)]);
}

#[test]
fn transform_keeps_what_the_function_gives() {
    let set = Selection::from_regions(Region::cursor(1).with_goal(5), [Region::cursor(3)]);
    assert_eq!(set.transform(|s| s), set);
}
