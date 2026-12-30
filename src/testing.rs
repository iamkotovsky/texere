//! Helpers shared by the tests of several modules: proptest strategies
//! and ways to turn random seeds into *valid* input.

use proptest::prelude::*;
use proptest::sample::Index;

use crate::change::{Edit, Operation, Patch};

/// Random text of up to `max` chars: any Unicode, including `\n`, `\r`
/// and multibyte chars.
pub(crate) fn text(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..=max).prop_map(String::from_iter)
}

/// All char boundaries of `s`, including `s.len()`.
pub(crate) fn char_boundaries(s: &str) -> Vec<usize> {
    s.char_indices().map(|(i, _)| i).chain([s.len()]).collect()
}

/// The seed of one edit: two positions and a replacement text. It only
/// becomes a real edit once a document is known (see `make_edits`).
pub(crate) type RawEdit = (Index, Index, String);

/// Up to 5 random edit seeds.
pub(crate) fn raw_edits() -> impl Strategy<Value = Vec<RawEdit>> {
    prop::collection::vec((any::<Index>(), any::<Index>(), text(5)), 0..6)
}

/// Turn seeds into a valid edit list for `doc`.
///
/// Trick: pick 2 random char boundaries per edit, sort all of them, and
/// pair them up. Sorted pairs are automatically ordered, non-overlapping
/// ranges (possibly empty or touching).
pub(crate) fn make_edits(doc: &str, raw: Vec<RawEdit>) -> Vec<Edit<'static>> {
    let boundaries = char_boundaries(doc);
    let mut points: Vec<usize> = raw
        .iter()
        .flat_map(|(a, b, _)| [*a.get(&boundaries), *b.get(&boundaries)])
        .collect();
    points.sort();
    points
        .chunks(2)
        .zip(raw)
        .map(|(p, (_, _, text))| Edit::new(p[0]..p[1], text))
        .collect()
}

/// Does a deletion of `patch` touch `pos`: is it inside deleted text, or
/// at either end? Mapping such a position depends on the path: through two
/// patches it can land on the other side of an insert than through their
/// composition.
pub(crate) fn touches_a_delete(patch: &Patch, pos: usize) -> bool {
    let mut at = 0;
    for op in patch.ops() {
        match op {
            Operation::Retain(n) => at += n,
            Operation::Delete(n) => {
                if at <= pos && pos <= at + n {
                    return true;
                }
                at += n;
            }
            Operation::Insert(_) => {}
        }
    }
    false
}
