//! Edit ops: `insert` and `delete`.

use super::*;

/// A document holding `text` with `regions`, the first primary.
pub(super) fn doc_with_regions(text: &str, regions: &[Region]) -> TestDoc {
    let mut doc = TestDoc::from_str(text);
    doc.set_regions(Regions::from_regions(regions[0], regions[1..].iter().copied()));
    doc
}

#[test]
fn insert_types_at_cursors_and_replaces_selections() {
    let mut doc = doc_with_regions("ab cd ef", &[Region::cursor(1), Region::new(3, 5)]);
    let patch = doc.run(insert("X")).cloned().unwrap();
    assert_eq!(doc.text().to_string(), "aXb X ef");
    assert_eq!(doc.regions().iter().copied().collect::<Vec<_>>(), [Region::cursor(2), Region::cursor(5)]);
    assert_eq!(patch.apply("ab cd ef").unwrap(), "aXb X ef");
    // A String works as well as a &str.
    doc.run(insert(String::from("!")));
    assert_eq!(doc.text().to_string(), "aX!b X! ef");
}

#[test]
fn delete_deletes_selections_and_leaves_cursors() {
    let mut doc = doc_with_regions("ab cd ef", &[Region::cursor(1), Region::new(3, 5)]);
    doc.run(delete());
    assert_eq!(doc.text().to_string(), "ab  ef");
    assert_eq!(heads(&doc), [1, 3]);
    // Only cursors: nothing to delete, no step.
    let mut doc = doc_with("abc", &[1]);
    assert_eq!(doc.run(delete()), None);
    assert!(!doc.history().can_undo());
}

#[test]
fn an_edit_is_one_undo_step() {
    let mut doc = doc_with("ab", &[1, 2]);
    doc.run(insert("xy"));
    assert_eq!(doc.text().to_string(), "axybxy");
    assert!(doc.undo().is_some());
    assert_eq!(doc.text().to_string(), "ab");
    assert_eq!(heads(&doc), [1, 2]);
    assert!(!doc.history().can_undo());
    assert!(doc.redo().is_some());
    assert_eq!(doc.text().to_string(), "axybxy");
    assert_eq!(heads(&doc), [3, 6]);
}

#[test]
fn a_motion_returns_no_patch() {
    let mut doc = doc_with("abc", &[0]);
    assert_eq!(doc.run(go(Right)), None);
}

/// A random selection on `text`: regions between pairs of char
/// boundaries, merged.
pub(super) fn selection_on(text: &str, seeds: &[(Index, Index)]) -> Regions {
    let bounds = char_boundaries(text);
    let mut all = seeds.iter().map(|(a, h)| Region::new(bounds[a.index(bounds.len())], bounds[h.index(bounds.len())]));
    Regions::from_regions(all.next().unwrap(), all)
}

proptest! {
    /// `run(insert(t))` replaces every region with `t`, `run(delete())`
    /// every region's text with nothing (cursors: nothing at all), as
    /// done by hand on a `String`; the regions become cursors after
    /// the new text, the patch takes the old text to the new one, and one
    /// undo brings back both text and selection, redo the new ones.
    #[test]
    fn edit_ops_agree_with_a_string_model(
        start in text(12),
        seeds in prop::collection::vec((any::<Index>(), any::<Index>()), 1..5),
        typed in text(3),
        typing in any::<bool>(),
    ) {
        let selection = selection_on(&start, &seeds);
        let mut doc = TestDoc::from_str(&start);
        doc.set_regions(selection.clone());
        let (patch, replacement) = if typing {
            (doc.run(insert(typed.as_str())).cloned(), typed.as_str())
        } else {
            (doc.run(delete()).cloned(), "")
        };
        let mut want = start.clone();
        let mut changed = false;
        for s in selection.iter().rev() {
            if typing || !s.is_cursor() {
                want.replace_range(s.range(), replacement);
                changed |= !s.is_cursor() || !replacement.is_empty();
            }
        }
        prop_assert_eq!(doc.text().to_string(), want.clone());
        prop_assert_eq!(patch.is_some(), changed);
        if let Some(patch) = &patch {
            prop_assert_eq!(patch.apply(&start).unwrap(), want.clone());
        }
        for s in doc.regions() {
            prop_assert!(s.is_cursor() || !changed);
            prop_assert!(want[..s.head].ends_with(replacement));
        }
        let after = doc.regions().clone();
        if changed {
            doc.undo();
            prop_assert_eq!(doc.text().to_string(), start);
            prop_assert_eq!(doc.regions(), &selection);
            doc.redo();
            prop_assert_eq!(doc.text().to_string(), want);
            prop_assert_eq!(doc.regions(), &after);
        } else {
            prop_assert!(!doc.history().can_undo());
        }
    }
}
