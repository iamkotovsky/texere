//! Motions and char rules, and how a command runs.

use super::*;

#[test]
fn go_without_rules_moves_one_char() {
    assert_eq!(after("aé🦀", 0, go(Right)), 1);
    assert_eq!(after("aé🦀", 1, go(Right)), 3);
    assert_eq!(after("aé🦀", 7, go(Left)), 3);
    assert_eq!(after("aé🦀", 7, go(Right)), 7); // the end: stays
    assert_eq!(after("aé🦀", 0, go(Left)), 0); // the start: stays
}

#[test]
fn by_goes_as_far_as_it_can() {
    assert_eq!(after("abcdef", 1, go(Right).by(3)), 4);
    assert_eq!(after("abcdef", 4, go(Right).by(10)), 6);
    assert_eq!(after("abcdef", 4, go(Left).by(10)), 0);
    assert_eq!(after("abcdef", 2, go(Right).by(0)), 2);
}

#[test]
fn over_skips_matching_chars() {
    assert_eq!(after("ab   cd", 2, go(Right).over(char::is_whitespace)), 5);
    assert_eq!(after("ab   cd", 5, go(Left).over(char::is_whitespace)), 2);
    assert_eq!(after("ab   cd", 0, go(Right).over(char::is_whitespace)), 0); // nothing to skip
    assert_eq!(after("aaa", 0, go(Right).over('a')), 3); // to the end
}

#[test]
fn until_stops_before_the_match_and_through_after_it() {
    let text = "f(a, b) + g";
    assert_eq!(after(text, 0, go(Right).until(')')), 6);
    assert_eq!(after(text, 0, go(Right).through(')')), 7);
    // Going left, "before" is on the right of the match.
    assert_eq!(after(text, 11, go(Left).until('(')), 2);
    assert_eq!(after(text, 11, go(Left).through('(')), 1);
    // Already before a match: `until` stays, `through` steps over it.
    assert_eq!(after(text, 6, go(Right).until(')')), 6);
    assert_eq!(after(text, 6, go(Right).through(')')), 7);
}

#[test]
fn a_rule_that_finds_nothing_leaves_the_selection_alone() {
    assert_eq!(after("abc", 1, go(Right).until('x')), 1);
    assert_eq!(after("abc", 1, go(Left).through('x')), 1);
    // A failed motion leaves a selection a selection, not a cursor.
    let mut doc = Document::from_str("abc");
    doc.set_selections(SelectionSet::single(Selection::new(0, 2)));
    doc.run(go(Right).until('x'));
    assert_eq!(doc.selections().primary(), Selection::new(0, 2));
    // And it is all or nothing: the `over` before the failing rule
    // doesn't count either.
    assert_eq!(after("a  b", 1, go(Right).over(' ').until('x')), 1);
}

#[test]
fn rules_add_up_in_order() {
    // The first rule replaces the implicit one char: no extra step.
    assert_eq!(after("  word next", 0, go(Right).over(' ')), 2);
    // Spaces, then a word: vim's `e`-like "to the end of the next word".
    let word_end = go(Right).over(' ').over(char::is_alphanumeric);
    assert_eq!(after("  word next", 0, word_end), 6);
    // `by` after a rule chains too.
    assert_eq!(after("  word next", 0, go(Right).over(' ').by(2)), 4);
}

#[test]
fn a_motion_moves_every_cursor_and_merges_those_that_meet() {
    let mut doc = doc_with("ab cd ef", &[0, 3, 6]);
    doc.run(go(Right).until(' '));
    assert_eq!(heads(&doc), [2, 5, 6]); // no space after "ef": that one stays
    doc.run(go(Right).by(10));
    assert_eq!(heads(&doc), [8]);
}

#[test]
// This motion is Copy (no captures), so clippy calls the `&` needless;
// the test is about running through `&C`.
#[allow(clippy::needless_borrows_for_generic_args)]
fn a_stored_command_runs_by_reference() {
    let mut doc = doc_with("one two three", &[0]);
    let next_word = go(Right).over(char::is_alphanumeric).over(' ');
    doc.run(&next_word);
    doc.run(&next_word);
    assert_eq!(heads(&doc), [8]);
}

#[test]
fn a_motion_changes_neither_text_nor_history() {
    let mut doc = doc_with("abc", &[0]);
    doc.run(insert("x"));
    doc.run(go(Right));
    assert_eq!(doc.text().to_string(), "xabc");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
}

proptest! {
    /// Random chains of rules, both ways, from every kind of position,
    /// agree with the plain definitions over a list of chars: where
    /// they end, and whether they fail (then the cursor stays).
    #[test]
    fn rules_agree_with_their_definitions(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just(' '), Just('\n'), Just('🦀')], 0..40),
        start in any::<Index>(),
        rules in prop::collection::vec(any_rule(), 1..4),
        right in any::<bool>(),
    ) {
        let text: String = chars.iter().collect();
        // Byte offset of each char index, the end included.
        let offsets: Vec<usize> = chars.iter().scan(0, |o, c| { let at = *o; *o += c.len_utf8(); Some(at) })
            .chain([text.len()]).collect();
        let at = start.index(chars.len() + 1);
        let tree = crate::text::PieceTree::from_str(&text);
        let mut scanner = tree.scanner(offsets[at]).unwrap();
        let ok = rules.iter().all(|r| if right { r.apply::<Right>(&mut scanner) } else { r.apply::<Left>(&mut scanner) });
        let want = rules.iter().try_fold(at, |i, r| r.model(&chars, i, right));
        prop_assert_eq!(ok, want.is_some());
        if let Some(i) = want {
            prop_assert_eq!(scanner.offset(), offsets[i]);
        }
    }
}
