//! `repeat` and `times`.

use super::*;

#[test]
fn repeat_runs_the_motion_again_as_one_motion() {
    let word = go(Right).over(char::is_alphanumeric).over(' ');
    let text = "one two three four";
    assert_eq!(after(text, 0, word.repeat(2)), 8); // vim 2w
    assert_eq!(after(text, 0, word.repeat(10)), 18); // as far as it can, not a failure
    assert_eq!(after("abcdef", 1, go(Right).repeat(3)), after("abcdef", 1, go(Right).by(3)));
    assert_eq!(after("abcdef", 2, go(Right).repeat(0)), 2);
    // Rules may follow: three chars, then the spaces after them.
    assert_eq!(after("abc   d", 0, go(Right).repeat(3).over(' ')), 6);
}

#[test]
fn a_failing_round_is_undone() {
    // Round 1: to the space and over it (3). Round 2: `until(' ')` runs to
    // the end and fails; the motion keeps round 1, not the end.
    assert_eq!(after("ab cd", 0, go(Right).until(' ').by(1).repeat(3)), 3);
    // A failed first round fails the motion.
    assert_eq!(after("ab cd", 1, go(Right).until('x').repeat(3)), 1);
}

#[test]
fn repeat_works_for_lines() {
    let text = "a\nb\nc\nd";
    assert_eq!(after(text, 0, go(Down).repeat(2)), 4);
    assert_eq!(after(text, 2, go(Down).repeat(10)), 6); // to the last line
    assert_eq!(after(text, 6, go(Down).repeat(2)), 6); // already there: fails
}

#[test]
fn times_repeats_the_op_and_repeat_the_motion() {
    let at = Selection::cursor(0);
    assert_eq!(selection_after("abcdef", at, go(Right).repeat(3).select()), Selection::new(0, 3));
    assert_eq!(selection_after("abcdef", at, go(Right).select().times(3)), Selection::new(2, 3));
    // `times` works on any op: the CUA left arrow twice on a selection
    // collapses it, then moves.
    let left = go(Left).when(is_cursor).otherwise(collapse(Start));
    assert_eq!(selection_after("hello", Selection::new(2, 4), left.times(2)), Selection::cursor(1));
}

impl super::sealed::Sealed for AnyRule {}

impl Rule for AnyRule {
    fn apply<D: Direction>(&self, s: &mut crate::text::Scanner<'_>) -> bool {
        AnyRule::apply::<D>(*self, s)
    }
}

proptest! {
    /// `repeat(n)` agrees with running the rule's definition round after
    /// round: stopping at the first round that fails (and keeping the
    /// rounds before it), failing only if the first one does.
    #[test]
    fn repeat_agrees_with_rounds_of_the_rule(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just(' '), Just('\n'), Just('🦀')], 0..40),
        start in any::<Index>(),
        rule in any_rule(),
        n in 0..5usize,
        right in any::<bool>(),
    ) {
        let text: String = chars.iter().collect();
        let offsets: Vec<usize> = chars.iter().scan(0, |o, c| { let at = *o; *o += c.len_utf8(); Some(at) })
            .chain([text.len()]).collect();
        let at = start.index(chars.len() + 1);
        let tree = crate::text::PieceTree::from_str(&text);
        let mut scanner = tree.scanner(offsets[at]).unwrap();
        let repeat = Repeat(rule, n);
        let ok = if right { repeat.apply::<Right>(&mut scanner) } else { repeat.apply::<Left>(&mut scanner) };
        let mut want = Some(at);
        let mut i = at;
        for round in 0..n {
            match rule.model(&chars, i, right) {
                Some(j) => i = j,
                None => {
                    want = (round > 0).then_some(i);
                    break;
                }
            }
            want = Some(i);
        }
        prop_assert_eq!(ok, want.is_some());
        if let Some(i) = want {
            prop_assert_eq!(scanner.offset(), offsets[i]);
        }
    }
}
