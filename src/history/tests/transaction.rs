//! `Transaction`: undoing one change, and merging two.

use super::*;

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
