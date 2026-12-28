//! Targets: the edges of the line and the text.

use super::*;

// "  let x = 1;  " 0..14, "\n" at 14; "second" 15..21; "" at 22; "last" 23..27.
const LINES: &str = "  let x = 1;  \nsecond\n\nlast";

#[test]
fn targets_jump_to_the_edges_of_the_line_and_text() {
    for (at, start, end) in [(5, 0, 14), (0, 0, 14), (14, 0, 14), (17, 15, 21), (22, 22, 22), (24, 23, 27), (27, 23, 27)] {
        assert_eq!(after(LINES, at, go(LineStart)), start, "LineStart from {at}");
        assert_eq!(after(LINES, at, go(LineEnd)), end, "LineEnd from {at}");
        assert_eq!(after(LINES, at, go(TextStart)), 0);
        assert_eq!(after(LINES, at, go(TextEnd)), 27);
    }
    assert_eq!(after("héllo wörld", 0, go(LineEnd)), 13);
}

#[test]
fn rules_after_a_jump_scan_into_the_text() {
    // From the line start rightwards, from the line end leftwards.
    assert_eq!(after(LINES, 5, go(LineStart).over(' ')), 2); // past the indentation
    assert_eq!(after(LINES, 5, go(LineEnd).over(' ')), 12); // back over trailing spaces
    assert_eq!(after(LINES, 5, go(LineEnd).until('x')), 7); // just after the x, seen from the right
    assert_eq!(after(LINES, 20, go(LineStart).by(4)), 19);
    assert_eq!(after("héllo", 4, go(LineStart).by(2)), 3); // chars, not bytes
    assert_eq!(after(LINES, 25, go(TextEnd).by(2)), 25);
    // A failing rule fails the motion: the selection stays.
    assert_eq!(after(LINES, 5, go(LineStart).until('#')), 5);
}

#[test]
fn targets_take_every_action_and_forget_the_goal() {
    let cursor = Selection::cursor(5).with_goal(3);
    assert_eq!(selection_after(LINES, cursor, go(LineEnd)), Selection::cursor(14));
    assert_eq!(selection_after(LINES, cursor, go(LineEnd).extend()), Selection::new(5, 14)); // Shift+End
    assert_eq!(selection_after(LINES, cursor, go(LineStart).select()), Selection::new(5, 0));
    // on(Start) jumps from the start's own line.
    let across = Selection::new(5, 17); // from line 0 to line 1
    assert_eq!(selection_after(LINES, across, go(LineStart).on(Start)), Selection::new(0, 17));
    assert_eq!(selection_after(LINES, across, go(LineEnd).on(End)), Selection::new(5, 21));
}

/// A target picked at runtime for the property test, with or without a
/// rule after the jump.
#[derive(Debug, Clone, Copy)]
enum AnyTarget {
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

fn run_target(text: &str, at: usize, target: AnyTarget, skip_spaces: bool) -> usize {
    macro_rules! with_rule {
        ($t:expr) => {
            if skip_spaces { after(text, at, go($t).over(' ')) } else { after(text, at, go($t)) }
        };
    }
    match target {
        AnyTarget::LineStart => with_rule!(LineStart),
        AnyTarget::LineEnd => with_rule!(LineEnd),
        AnyTarget::TextStart => with_rule!(TextStart),
        AnyTarget::TextEnd => with_rule!(TextEnd),
    }
}

proptest! {
    /// Every target from every kind of place agrees with a model that
    /// looks for the `\n`s around the cursor; `over(' ')` after the jump
    /// skips spaces into the text (right from a start, left from an end).
    #[test]
    fn targets_agree_with_a_model(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just(' '), Just('é'), Just('\n')], 0..40),
        start in any::<Index>(),
        target in prop_oneof![Just(AnyTarget::LineStart), Just(AnyTarget::LineEnd), Just(AnyTarget::TextStart), Just(AnyTarget::TextEnd)],
        skip_spaces in any::<bool>(),
    ) {
        let text: String = chars.iter().collect();
        let boundaries = crate::testing::char_boundaries(&text);
        let at = boundaries[start.index(boundaries.len())];
        let (jump, rightwards) = match target {
            AnyTarget::LineStart => (text[..at].rfind('\n').map_or(0, |i| i + 1), true),
            AnyTarget::LineEnd => (text[at..].find('\n').map_or(text.len(), |i| at + i), false),
            AnyTarget::TextStart => (0, true),
            AnyTarget::TextEnd => (text.len(), false),
        };
        let want = if !skip_spaces {
            jump
        } else if rightwards {
            jump + text[jump..].len() - text[jump..].trim_start_matches(' ').len()
        } else {
            text[..jump].trim_end_matches(' ').len()
        };
        prop_assert_eq!(run_target(&text, at, target, skip_spaces), want);
    }
}
