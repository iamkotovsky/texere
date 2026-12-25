use proptest::prelude::*;

use super::*;
use crate::change::Edit;
use crate::selection::Selection;
use crate::testing::{make_edits, raw_edits, text};

/// The patch of `edits` on `doc`.
fn patch(doc: &str, edits: &[(std::ops::Range<usize>, &'static str)]) -> Patch {
    Patch::from_edits(doc, edits.iter().map(|(r, t)| Edit::new(r.clone(), *t))).unwrap()
}

fn cursor(pos: usize) -> SelectionSet {
    SelectionSet::single(Selection::cursor(pos))
}

#[test]
fn undo_puts_back_deleted_text() {
    // "hello world", "world" selected and deleted.
    let doc = "hello world";
    let before = SelectionSet::single(Selection::new(6, 11));
    let t = Transaction::new(doc, patch(doc, &[(6..11, "")]), before.clone(), cursor(6)).unwrap();
    let after = t.patch().apply(doc).unwrap();
    assert_eq!(after, "hello ");
    assert_eq!(t.inverse().apply(&after).unwrap(), doc);
    assert_eq!((t.selections_before(), t.selections_after()), (&before, &cursor(6)));
}

#[test]
fn a_transaction_for_another_document_is_refused() {
    let p = patch("hello", &[(5..5, "!")]);
    assert_eq!(
        Transaction::new("hi", p, cursor(0), cursor(0)),
        Err(ApplyError::LengthMismatch { expected: 5, actual: 2 })
    );
}

#[test]
fn typed_letters_merge_into_one_step() {
    let mut doc = String::from("ab");
    let mut word: Option<Transaction> = None;
    for (i, letter) in ["x", "y", "z"].into_iter().enumerate() {
        let at = 1 + i;
        let t = Transaction::new(doc.as_str(), patch(&doc, &[(at..at, letter)]), cursor(at), cursor(at + 1))
            .unwrap();
        doc = t.patch().apply(&doc).unwrap();
        word = Some(match word {
            Some(w) => w.merge(&t).unwrap(),
            None => t,
        });
    }
    let word = word.unwrap();
    assert_eq!(doc, "axyzb");
    assert_eq!(word.patch(), &patch("ab", &[(1..1, "xyz")]));
    assert_eq!(word.inverse().apply(&doc).unwrap(), "ab");
    assert_eq!((word.selections_before(), word.selections_after()), (&cursor(1), &cursor(4)));
}

#[test]
fn merging_steps_that_do_not_follow_is_refused() {
    let first = Transaction::new("ab", patch("ab", &[(1..1, "x")]), cursor(1), cursor(2)).unwrap();
    let unrelated = first.clone(); // made for "ab", but first leaves "axb"
    // unrelated expects 2 bytes, first leaves 3.
    assert_eq!(first.merge(&unrelated), Err(ApplyError::LengthMismatch { expected: 2, actual: 3 }));
}

proptest! {
    /// Undo after the change gives the old document, redo after undo the
    /// new one.
    #[test]
    fn undo_and_redo_go_back_and_forth(doc in text(20), raw in raw_edits()) {
        let p = Patch::from_edits(doc.as_str(), make_edits(&doc, raw)).unwrap();
        let t = Transaction::new(doc.as_str(), p, cursor(0), cursor(0)).unwrap();
        let after = t.patch().apply(&doc).unwrap();
        let undone = t.inverse().apply(&after).unwrap();
        prop_assert_eq!(&undone, &doc);
        prop_assert_eq!(t.patch().apply(&undone).unwrap(), after);
    }

    /// A merged transaction does what both do one after the other, and
    /// its undo takes both back.
    #[test]
    fn a_merged_step_is_both_steps(doc in text(20), raw1 in raw_edits(), raw2 in raw_edits()) {
        let p1 = Patch::from_edits(doc.as_str(), make_edits(&doc, raw1)).unwrap();
        let t1 = Transaction::new(doc.as_str(), p1, cursor(0), cursor(1)).unwrap();
        let doc1 = t1.patch().apply(&doc).unwrap();
        let p2 = Patch::from_edits(doc1.as_str(), make_edits(&doc1, raw2)).unwrap();
        let t2 = Transaction::new(doc1.as_str(), p2, cursor(1), cursor(2)).unwrap();
        let doc2 = t2.patch().apply(&doc1).unwrap();

        let both = t1.merge(&t2).unwrap();
        prop_assert_eq!(both.patch().apply(&doc).unwrap(), doc2.clone());
        prop_assert_eq!(both.inverse().apply(&doc2).unwrap(), doc);
        prop_assert_eq!((both.selections_before(), both.selections_after()), (&cursor(0), &cursor(2)));
    }
}
