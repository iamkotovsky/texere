use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::document::Document;
use crate::selection::{Selection, SelectionSet};

/// A document holding `text` with cursors at `cursors`, the first primary.
fn doc_with(text: &str, cursors: &[usize]) -> Document {
    let mut doc = Document::from_str(text);
    let mut cursors = cursors.iter().map(|&c| Selection::cursor(c));
    doc.set_selections(SelectionSet::new(cursors.next().unwrap(), cursors));
    doc
}

/// The heads of the document's selections, in order.
fn heads(doc: &Document) -> Vec<usize> {
    doc.selections().iter().map(|s| s.head).collect()
}

/// Run `command` on `text` with a cursor at `at`; where it ended.
fn after(text: &str, at: usize, command: impl Command) -> usize {
    let mut doc = doc_with(text, &[at]);
    doc.run(command);
    heads(&doc)[0]
}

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
    doc.insert("x");
    doc.run(go(Right));
    assert_eq!(doc.text().to_string(), "xabc");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
}

/// A rule picked at runtime, for the property test: the same rules the
/// builders make, applied one after the other, as `Chain` does.
#[derive(Debug, Clone, Copy)]
enum AnyRule {
    By(usize),
    OverSpace,
    OverLetters,
    Until(char),
    Through(char),
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic()
}

impl AnyRule {
    fn apply<D: Direction>(self, s: &mut crate::text::Scanner<'_>) -> bool {
        match self {
            AnyRule::By(n) => By(n).apply::<D>(s),
            AnyRule::OverSpace => Over(' ').apply::<D>(s),
            AnyRule::OverLetters => Over(is_letter).apply::<D>(s),
            AnyRule::Until(c) => Until(c).apply::<D>(s),
            AnyRule::Through(c) => Through(c).apply::<D>(s),
        }
    }

    /// The same rule on a list of chars, `at` a char index; `None` if
    /// it fails. Written plainly, as the definition of each rule.
    fn model(self, chars: &[char], at: usize, right: bool) -> Option<usize> {
        let ahead = |i: usize| if right { chars.get(i).copied() } else { i.checked_sub(1).map(|j| chars[j]) };
        let step = |i: usize| if right { i + 1 } else { i - 1 };
        let mut i = at;
        let skip_while = |mut i: usize, f: &dyn Fn(char) -> bool| {
            while ahead(i).is_some_and(f) {
                i = step(i);
            }
            i
        };
        match self {
            AnyRule::By(n) => {
                let room = if right { chars.len() - at } else { at };
                let moved = n.min(room);
                if moved == 0 && n > 0 {
                    return None;
                }
                Some(if right { at + moved } else { at - moved })
            }
            AnyRule::OverSpace => Some(skip_while(i, &|c| c == ' ')),
            AnyRule::OverLetters => Some(skip_while(i, &is_letter)),
            AnyRule::Until(m) | AnyRule::Through(m) => {
                i = skip_while(i, &|c| c != m);
                ahead(i)?; // the end, no match
                Some(if matches!(self, AnyRule::Through(_)) { step(i) } else { i })
            }
        }
    }
}

fn any_rule() -> impl Strategy<Value = AnyRule> {
    let target = prop_oneof![Just(' '), Just('é'), Just('\n'), Just('🦀')];
    prop_oneof![
        (0..4usize).prop_map(AnyRule::By),
        Just(AnyRule::OverSpace),
        Just(AnyRule::OverLetters),
        target.clone().prop_map(AnyRule::Until),
        target.prop_map(AnyRule::Through),
    ]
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

/// Run `command` on `text` with one selection; the selection after it.
fn selection_after(text: &str, selection: Selection, command: impl Command) -> Selection {
    let mut doc = Document::from_str(text);
    doc.set_selections(SelectionSet::single(selection));
    doc.run(command);
    doc.selections().primary()
}

#[test]
fn actions_place_the_selection() {
    let text = "hello world";
    let sel = Selection::new(2, 5); // he[llo] world, head at 5
    assert_eq!(selection_after(text, sel, go(Right)), Selection::cursor(6));
    assert_eq!(selection_after(text, sel, go(Left)), Selection::cursor(4)); // no collapse first
    assert_eq!(selection_after(text, sel, go(Right).extend()), Selection::new(2, 6));
    assert_eq!(selection_after(text, sel, go(Right).select()), Selection::new(5, 6));
    assert_eq!(selection_after(text, sel, go(Right).on(Start)), Selection::new(3, 5));
    assert_eq!(selection_after(text, sel, go(Left).on(End)), Selection::new(2, 4));
    assert_eq!(selection_after(text, sel, go(Right).on(Anchor)), Selection::new(3, 5));
}

#[test]
fn the_action_can_come_anywhere_among_the_rules() {
    let text = "ab   cd";
    let sel = Selection::cursor(2);
    let early = selection_after(text, sel, go(Right).select().over(' '));
    let late = selection_after(text, sel, go(Right).over(' ').select());
    assert_eq!(early, Selection::new(2, 5));
    assert_eq!(early, late);
}

#[test]
fn start_and_end_never_cross() {
    let text = "hello world";
    // Forward (anchor 2, head 5) and backward (anchor 5, head 2).
    for sel in [Selection::new(2, 5), Selection::new(5, 2)] {
        assert_eq!(selection_after(text, sel, go(Right).by(5).on(Start)), Selection::cursor(5));
        assert_eq!(selection_after(text, sel, go(Left).by(5).on(End)), Selection::cursor(2));
        // Exactly onto the other end: a cursor there too.
        assert_eq!(selection_after(text, sel, go(Right).by(3).on(Start)), Selection::cursor(5));
    }
}

#[test]
fn start_and_end_keep_their_role_in_a_backward_selection() {
    let text = "hello world";
    let back = Selection::new(5, 2); // the head is the start
    assert_eq!(selection_after(text, back, go(Right).on(Start)), Selection::new(5, 3));
    assert_eq!(selection_after(text, back, go(Left).on(End)), Selection::new(4, 2));
    // Growing works from a cursor: the start grows left, the end right.
    let cursor = Selection::cursor(5);
    assert_eq!(selection_after(text, cursor, go(Left).by(2).on(Start)), Selection::new(3, 5));
    assert_eq!(selection_after(text, cursor, go(Right).by(2).on(End)), Selection::new(5, 7));
}

#[test]
fn the_anchor_may_pass_the_head() {
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after("hello world", sel, go(Right).by(5).on(Anchor)), Selection::new(7, 5));
}

#[test]
fn a_failed_motion_leaves_the_selection_under_every_action() {
    let text = "hello world";
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after(text, sel, go(Right).until('x')), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').extend()), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').select()), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').on(Start)), sel);
    assert_eq!(selection_after(text, sel, go(Left).until('x').on(End)), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').on(Anchor)), sel);
}

/// The six actions, picked at runtime for the property test.
#[derive(Debug, Clone, Copy)]
enum AnyAction {
    Move,
    Extend,
    Select,
    On(Side),
}

fn any_action() -> impl Strategy<Value = AnyAction> {
    prop_oneof![
        Just(AnyAction::Move),
        Just(AnyAction::Extend),
        Just(AnyAction::Select),
        Just(AnyAction::On(Start)),
        Just(AnyAction::On(End)),
        Just(AnyAction::On(Anchor)),
        Just(AnyAction::On(Head)),
    ]
}

/// `go(dir).by(n)` with `action`, run on `sel`.
fn run_by(text: &str, sel: Selection, action: AnyAction, right: bool, n: usize) -> Selection {
    macro_rules! with_action {
        ($motion:expr) => {
            match action {
                AnyAction::Move => selection_after(text, sel, $motion),
                AnyAction::Extend => selection_after(text, sel, $motion.extend()),
                AnyAction::Select => selection_after(text, sel, $motion.select()),
                AnyAction::On(side) => selection_after(text, sel, $motion.on(side)),
            }
        };
    }
    if right { with_action!(go(Right).by(n)) } else { with_action!(go(Left).by(n)) }
}

proptest! {
    /// Each action against its definition: from the end it starts at,
    /// `by(n)` goes to `to` (or fails, and nothing changes), and the
    /// selection is what the action says.
    #[test]
    fn actions_agree_with_their_definitions(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀')], 0..20),
        anchor in any::<Index>(),
        head in any::<Index>(),
        action in any_action(),
        right in any::<bool>(),
        n in 0..6usize,
    ) {
        let text: String = chars.iter().collect();
        let boundaries = crate::testing::char_boundaries(&text);
        let sel = Selection::new(boundaries[anchor.index(boundaries.len())], boundaries[head.index(boundaries.len())]);
        let from = match action {
            AnyAction::On(Start) => sel.start(),
            AnyAction::On(End) => sel.end(),
            AnyAction::On(Anchor) => sel.anchor,
            AnyAction::On(Head) => sel.head,
            _ => sel.head,
        };
        // `by(n)` in chars: as far as there are, failing only if none.
        let at = boundaries.iter().position(|&b| b == from).unwrap();
        let to_index = if right { (at + n).min(boundaries.len() - 1) } else { at.saturating_sub(n) };
        let new = run_by(&text, sel, action, right, n);
        if to_index == at && n > 0 {
            prop_assert_eq!(new, sel); // failed: unchanged
            return Ok(());
        }
        let to = boundaries[to_index];
        match action {
            AnyAction::Move => prop_assert_eq!(new, Selection::cursor(to)),
            AnyAction::Extend | AnyAction::On(Head) => prop_assert_eq!(new, Selection::new(sel.anchor, to)),
            AnyAction::Select => prop_assert_eq!(new, Selection::new(from, to)),
            AnyAction::On(Anchor) => prop_assert_eq!(new, Selection::new(to, sel.head)),
            AnyAction::On(Start) => {
                // The end stays; the start goes to `to`, but never past it.
                prop_assert_eq!(new.end(), sel.end());
                prop_assert_eq!(new.start(), to.min(sel.end()));
                if !new.is_cursor() && !sel.is_cursor() {
                    prop_assert_eq!(new.anchor <= new.head, sel.anchor <= sel.head); // the direction stays
                }
            }
            AnyAction::On(End) => {
                prop_assert_eq!(new.start(), sel.start());
                prop_assert_eq!(new.end(), to.max(sel.start()));
                if !new.is_cursor() && !sel.is_cursor() {
                    prop_assert_eq!(new.anchor <= new.head, sel.anchor <= sel.head);
                }
            }
        }
    }
}

fn cursor_with_goal(at: usize, goal: usize) -> Selection {
    Selection::cursor(at).with_goal(goal)
}

#[test]
fn down_and_up_keep_the_goal_column() {
    let text = "a long line\nshort\nanother long line";
    let mut doc = doc_with(text, &[11]); // the end of "a long line", column 11
    doc.run(go(Down));
    assert_eq!(doc.selections().primary(), cursor_with_goal(17, 11)); // "short" is shorter: its end
    doc.run(go(Down));
    assert_eq!(doc.selections().primary(), cursor_with_goal(29, 11)); // column 11 again
    doc.run(go(Up).by(2));
    assert_eq!(doc.selections().primary(), cursor_with_goal(11, 11));
}

#[test]
fn columns_count_chars() {
    // "héllo\n" is 7 bytes; "hé" is column 2, and so is "wö".
    assert_eq!(selection_after("héllo\nwörld", Selection::cursor(3), go(Down)), cursor_with_goal(10, 2));
    assert_eq!(selection_after("héllo\nwörld", Selection::cursor(10), go(Up)), cursor_with_goal(3, 2));
}

#[test]
fn there_is_no_line_past_the_first_or_last() {
    let text = "one\ntwo";
    assert_eq!(selection_after(text, Selection::cursor(2), go(Up)), Selection::cursor(2));
    assert_eq!(selection_after(text, Selection::cursor(6), go(Down)), Selection::cursor(6));
    // `by(n)` goes as far as there are lines.
    assert_eq!(selection_after("a\nb\nc", Selection::cursor(0), go(Down).by(10)), cursor_with_goal(4, 0));
}

#[test]
fn moving_sideways_forgets_the_goal() {
    let mut doc = doc_with("long line\nab\nlong line", &[8]);
    doc.run(go(Down)); // to the end of "ab", goal 8
    doc.run(go(Left)); // column 1, no goal
    doc.run(go(Down));
    assert_eq!(doc.selections().primary(), cursor_with_goal(14, 1));
}

#[test]
fn vertical_motion_takes_every_action() {
    let text = "hello\nworld\nagain";
    let sel = Selection::cursor(2).with_goal(2);
    assert_eq!(selection_after(text, sel, go(Down).extend()), Selection::new(2, 8).with_goal(2));
    assert_eq!(selection_after(text, sel, go(Down).select()), Selection::new(2, 8).with_goal(2));
    // A selection moves from its head, without collapsing first.
    let selected = Selection::new(0, 8).with_goal(2); // head on line 1
    assert_eq!(selection_after(text, selected, go(Down)), cursor_with_goal(14, 2));
    // The goal belongs to the head: moving the anchor starts from its own
    // column and keeps no goal.
    assert_eq!(selection_after(text, selected, go(Down).on(Anchor)), Selection::new(6, 8));
    // on(End) here moves the head: it keeps the goal.
    assert_eq!(selection_after(text, selected, go(Down).on(End)), Selection::new(0, 14).with_goal(2));
}

/// A move for the vertical property test.
#[derive(Debug, Clone, Copy)]
enum Key {
    Up,
    Down,
    Right,
}

proptest! {
    /// Random walks of ↑ ↓ → with a cursor agree with a plain model: lines
    /// as lists of chars, the column in chars, the goal kept by vertical
    /// moves and dropped by sideways ones, nothing changed by a move that
    /// can't be made.
    #[test]
    fn vertical_motion_agrees_with_a_model(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('\n'), Just('🦀')], 0..40),
        start in any::<Index>(),
        steps in prop::collection::vec(prop_oneof![Just(Key::Up), Just(Key::Down), Just(Key::Right)], 1..30),
    ) {
        let text: String = chars.iter().collect();
        let lines: Vec<&str> = text.split('\n').collect();
        let line_starts: Vec<usize> = lines.iter().scan(0, |o, l| { let at = *o; *o += l.len() + 1; Some(at) }).collect();
        let boundaries = crate::testing::char_boundaries(&text);
        let mut offset = boundaries[start.index(boundaries.len())];
        let mut goal: Option<usize> = None;
        let mut doc = doc_with(&text, &[offset]);
        for step in steps {
            match step {
                Key::Right => {
                    doc.run(go(Right));
                    if let Some(c) = text[offset..].chars().next() {
                        offset += c.len_utf8();
                        goal = None;
                    }
                }
                Key::Up | Key::Down => {
                    let up = matches!(step, Key::Up);
                    if up { doc.run(go(Up)); } else { doc.run(go(Down)); }
                    let line = line_starts.iter().rposition(|&s| s <= offset).unwrap();
                    let column = text[line_starts[line]..offset].chars().count();
                    let target = if up { line.checked_sub(1) } else { (line + 1 < lines.len()).then_some(line + 1) };
                    if let Some(target) = target {
                        let g = goal.unwrap_or(column);
                        let in_line: usize = lines[target].chars().take(g).map(char::len_utf8).sum();
                        offset = line_starts[target] + in_line;
                        goal = Some(g);
                    }
                }
            }
            let want = Selection { anchor: offset, head: offset, goal };
            prop_assert_eq!(doc.selections().primary(), want, "after {:?}", step);
        }
    }
}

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

#[test]
fn when_runs_the_op_only_where_the_guard_holds() {
    let mut doc = Document::from_str("abcdefgh");
    doc.set_selections(SelectionSet::new(Selection::cursor(1), [Selection::new(3, 5)]));
    doc.run(go(Right).when(is_cursor));
    assert_eq!(selections_of(&doc), [Selection::cursor(2), Selection::new(3, 5)]); // the selection stays
    doc.run(go(Right).when(is_cursor).otherwise(collapse(End)));
    assert_eq!(selections_of(&doc), [Selection::cursor(3), Selection::cursor(5)]);
}

#[test]
fn collapse_goes_to_one_end() {
    let back = Selection::new(5, 2); // anchor 5, head 2
    for (side, at) in [(Start, 2), (End, 5), (Head, 2), (Anchor, 5)] {
        assert_eq!(selection_after("hello world", back, collapse(side)), Selection::cursor(at));
    }
}

#[test]
fn on_head_is_extend() {
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after("hello world", sel, go(Right).on(Head)), selection_after("hello world", sel, go(Right).extend()));
}

#[test]
fn fallback_runs_where_the_op_changed_nothing() {
    // `until` fails on the first cursor only: the fallback moves just it.
    let mut doc = doc_with("ab cd x", &[0, 3]);
    doc.run(go(Right).until('x').when(|s: &Selection| s.head > 0).fallback(go(Right).by(2)));
    assert_eq!(heads(&doc), [2, 6]);
}

#[test]
fn smart_home_toggles_between_the_indentation_and_the_line_start() {
    let home = go(LineStart).over(' ').fallback(go(LineStart));
    let mut doc = doc_with("    let x\n    y", &[9]);
    for want in [4, 0, 4, 0] {
        doc.run(home);
        assert_eq!(heads(&doc), [want]);
    }
    // After a vertical move the cursor has a goal column; landing where it
    // is still counts as unchanged, so Home still toggles.
    let mut doc = doc_with("    let x\n    y", &[15]);
    doc.run(go(Up)); // to column 5 on the first line, goal 5
    doc.run(go(LineStart).over(' ')); // to 4
    doc.run(go(Down)); // to 14, the end of "    y", goal 4
    doc.run(go(Up)); // back to 4, with goal 4
    doc.run(home);
    assert_eq!(heads(&doc), [0]);
}

/// The document's selections, in order.
fn selections_of(doc: &Document) -> Vec<Selection> {
    doc.selections().iter().copied().collect()
}

proptest! {
    /// The CUA arrows built from parts behave as the hand-written ones,
    /// on several cursors and selections at once, with and without Shift:
    /// the old commands are the model.
    #[test]
    fn cua_arrows_from_parts_match_the_hand_written_ones(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('\n'), Just('🦀')], 0..30),
        ends in prop::collection::vec((any::<Index>(), any::<Index>()), 1..5),
        right in any::<bool>(),
        shift in any::<bool>(),
    ) {
        let text: String = chars.iter().collect();
        let boundaries = crate::testing::char_boundaries(&text);
        let mut sels = ends.iter().map(|(a, h)| Selection::new(boundaries[a.index(boundaries.len())], boundaries[h.index(boundaries.len())]));
        let set = SelectionSet::new(sels.next().unwrap(), sels);
        let mut old = Document::from_str(&text);
        old.set_selections(set.clone());
        let mut new = Document::from_str(&text);
        new.set_selections(set);
        match (right, shift) {
            (false, false) => {
                old.move_left(false);
                new.run(go(Left).when(is_cursor).otherwise(collapse(Start)));
            }
            (true, false) => {
                old.move_right(false);
                new.run(go(Right).when(is_cursor).otherwise(collapse(End)));
            }
            (false, true) => {
                old.move_left(true);
                new.run(go(Left).extend());
            }
            (true, true) => {
                old.move_right(true);
                new.run(go(Right).extend());
            }
        }
        prop_assert_eq!(selections_of(&new), selections_of(&old));
        prop_assert_eq!(new.selections().primary_index(), old.selections().primary_index());
    }
}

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

// ---- Edit ops ----

/// A document holding `text` with `selections`, the first primary.
fn doc_with_selections(text: &str, selections: &[Selection]) -> Document {
    let mut doc = Document::from_str(text);
    doc.set_selections(SelectionSet::new(selections[0], selections[1..].iter().copied()));
    doc
}

#[test]
fn insert_types_at_cursors_and_replaces_selections() {
    let mut doc = doc_with_selections("ab cd ef", &[Selection::cursor(1), Selection::new(3, 5)]);
    let patch = doc.run(insert("X")).unwrap();
    assert_eq!(doc.text().to_string(), "aXb X ef");
    assert_eq!(doc.selections().iter().copied().collect::<Vec<_>>(), [Selection::cursor(2), Selection::cursor(5)]);
    assert_eq!(patch.apply("ab cd ef").unwrap(), "aXb X ef");
    // A String works as well as a &str.
    doc.run(insert(String::from("!")));
    assert_eq!(doc.text().to_string(), "aX!b X! ef");
}

#[test]
fn delete_deletes_selections_and_leaves_cursors() {
    let mut doc = doc_with_selections("ab cd ef", &[Selection::cursor(1), Selection::new(3, 5)]);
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
fn a_command_edit_never_joins_the_typing_step() {
    let mut doc = doc_with("", &[0]);
    doc.insert("a");
    doc.run(insert("b"));
    doc.insert("c"); // its own step too: run closed the group
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
    doc.undo();
    assert_eq!(doc.text().to_string(), "a");
}

#[test]
fn a_motion_returns_no_patch() {
    let mut doc = doc_with("abc", &[0]);
    assert_eq!(doc.run(go(Right)), None);
}

/// Random selections on `text`: pairs of char boundaries, merged.
fn selections_on(text: &str, seeds: &[(Index, Index)]) -> SelectionSet {
    let bounds = crate::testing::char_boundaries(text);
    let mut all = seeds.iter().map(|(a, h)| Selection::new(bounds[a.index(bounds.len())], bounds[h.index(bounds.len())]));
    SelectionSet::new(all.next().unwrap(), all)
}

proptest! {
    /// `run(insert(t))` is `paste(t)`, and `run(delete())` is `paste("")`:
    /// the same text, selections and patch, and undo and redo take both
    /// to the same place. (`paste`, not `insert`: a step of its own.)
    #[test]
    fn edit_ops_agree_with_paste(
        start in crate::testing::text(12),
        seeds in prop::collection::vec((any::<Index>(), any::<Index>()), 1..5),
        typed in crate::testing::text(3),
        typing in any::<bool>(),
    ) {
        let selections = selections_on(&start, &seeds);
        let mut ours = Document::from_str(&start);
        ours.set_selections(selections.clone());
        let mut model = Document::from_str(&start);
        model.set_selections(selections);
        let (patch, want) = if typing {
            (ours.run(insert(typed.as_str())), model.paste(&typed))
        } else {
            (ours.run(delete()), model.paste(""))
        };
        prop_assert_eq!(patch, (!want.is_identity()).then_some(want));
        prop_assert_eq!(ours.text().to_string(), model.text().to_string());
        prop_assert_eq!(ours.selections(), model.selections());
        prop_assert_eq!(ours.undo(), model.undo());
        prop_assert_eq!(ours.text().to_string(), start);
        prop_assert_eq!(ours.selections(), model.selections());
        prop_assert_eq!(ours.redo(), model.redo());
        prop_assert_eq!(ours.selections(), model.selections());
    }
}

// ---- then ----

/// The CUA Backspace from parts: a cursor takes the char before it, a
/// selection itself, and then it all goes.
fn backspace() -> impl Command {
    go(Left).extend().when(is_cursor).then(delete())
}

#[test]
fn then_runs_on_what_the_first_left() {
    // vim dw: select to the next word, then delete.
    let mut doc = doc_with("one two", &[0]);
    doc.run(go(Right).over(is_letter).over(' ').select().then(delete()));
    assert_eq!(doc.text().to_string(), "two");
    assert_eq!(heads(&doc), [0]);
}

#[test]
fn undo_goes_back_to_where_the_command_started() {
    let mut doc = doc_with("abc", &[2]);
    doc.run(backspace());
    assert_eq!(doc.text().to_string(), "ac");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
    // The cursor, not the char the command selected on the way.
    assert_eq!(doc.selections().iter().copied().collect::<Vec<_>>(), [Selection::cursor(2)]);
}

#[test]
fn redo_goes_to_where_the_command_ended() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("()").then(go(Left)));
    assert_eq!(heads(&doc), [1]);
    doc.undo();
    doc.redo();
    assert_eq!(doc.text().to_string(), "()");
    assert_eq!(heads(&doc), [1]); // between, not after `)`
}

#[test]
fn several_edits_are_one_step() {
    let mut doc = doc_with("ab", &[1]);
    let patch = doc.run(insert("(").then(go(Right)).then(insert(")"))).unwrap();
    assert_eq!(doc.text().to_string(), "a(b)");
    assert_eq!(patch.apply("ab").unwrap(), "a(b)");
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
    assert!(!doc.history().can_undo());
}

#[test]
fn two_motions_are_two_passes() {
    // 0..2 and 1..3 overlap and merge into 0..3 before the collapse,
    // which leaves one cursor. Applied to each selection on its own, the
    // collapse would leave two, at 0 and 1.
    let mut doc = doc_with("abcd", &[0, 1]);
    doc.run(go(Right).by(2).extend().then(collapse(Start)));
    assert_eq!(heads(&doc), [0]);
}

proptest! {
    /// Backspace from parts is `delete_backward`: the same text,
    /// selections and patch, and undo and redo agree.
    #[test]
    fn backspace_from_parts_is_delete_backward(
        start in crate::testing::text(12),
        seeds in prop::collection::vec((any::<Index>(), any::<Index>()), 1..5),
    ) {
        let selections = selections_on(&start, &seeds);
        let mut ours = Document::from_str(&start);
        ours.set_selections(selections.clone());
        let mut model = Document::from_str(&start);
        model.set_selections(selections);
        let patch = ours.run(backspace());
        let want = model.delete_backward();
        prop_assert_eq!(patch, (!want.is_identity()).then_some(want));
        prop_assert_eq!(ours.text().to_string(), model.text().to_string());
        prop_assert_eq!(ours.selections(), model.selections());
        prop_assert_eq!(ours.undo(), model.undo());
        prop_assert_eq!(ours.selections(), model.selections());
        prop_assert_eq!(ours.redo(), model.redo());
        prop_assert_eq!(ours.selections(), model.selections());
    }
}

// ---- Step ----

/// Undo until nothing is left; the texts on the way, newest first.
fn undo_all(doc: &mut Document) -> Vec<String> {
    let mut texts = Vec::new();
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    texts
}

#[test]
fn every_command_is_a_new_step_by_default() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::New));
    doc.run(insert("c"));
    assert_eq!(undo_all(&mut doc), ["ab", "a", ""]);
}

#[test]
fn an_insert_session_joins_into_one_step() {
    let mut doc = doc_with("x", &[0, 1]);
    doc.run(insert("a"));
    for key in ["b", "c", "\n", "d"] {
        doc.run(insert(key).step(Step::Join));
    }
    assert_eq!(doc.text().to_string(), "abc\ndxabc\nd");
    assert_eq!(undo_all(&mut doc), ["x"]);
    doc.redo();
    assert_eq!(heads(&doc), [5, 11]);
}

#[test]
fn a_join_after_a_motion_in_the_same_command_still_joins() {
    // The auto-pair's step ends between the parens, where the next key
    // starts: the step's end was set after the motion.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("()").then(go(Left)));
    doc.run(insert("x").step(Step::Join));
    assert_eq!(doc.text().to_string(), "(x)");
    assert_eq!(undo_all(&mut doc), [""]);
}

#[test]
fn history_refuses_joins_that_make_no_sense() {
    // The cursor moved in between.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("ab"));
    doc.run(go(Left));
    doc.run(insert("x").step(Step::Join));
    assert_eq!(undo_all(&mut doc), ["ab", ""]);
    // After an undo.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::Join));
    doc.undo();
    doc.run(insert("c").step(Step::Join));
    assert_eq!(doc.text().to_string(), "c");
    assert_eq!(undo_all(&mut doc), [""]);
    // At the save point.
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.mark_saved();
    doc.run(insert("b").step(Step::Join));
    doc.undo();
    assert!(!doc.is_modified()); // back to exactly what was saved
}

#[test]
fn the_outer_step_wins_and_motions_record_nothing() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    doc.run(insert("b").step(Step::New).step(Step::Join));
    assert_eq!(undo_all(&mut doc), [""]);
    let mut doc = doc_with("ab", &[0]);
    doc.run(go(Right).step(Step::Join));
    assert!(!doc.history().can_undo());
}

#[test]
fn a_long_session_is_one_step() {
    let mut doc = doc_with("", &[0]);
    doc.run(insert("a"));
    for _ in 0..10_000 {
        doc.run(insert("a").step(Step::Join));
    }
    assert_eq!(doc.text().len(), 10_001);
    assert_eq!(undo_all(&mut doc), [""]);
}
