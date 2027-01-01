//! Vertical motion and the goal column.

use super::*;

fn cursor_with_goal(at: usize, goal: usize) -> Region {
    Region::cursor(at).with_goal(goal)
}

#[test]
fn down_and_up_keep_the_goal_column() {
    let text = "a long line\nshort\nanother long line";
    let mut doc = doc_with(text, &[11]); // the end of "a long line", column 11
    doc.run(go(Down));
    assert_eq!(doc.regions().primary(), cursor_with_goal(17, 11)); // "short" is shorter: its end
    doc.run(go(Down));
    assert_eq!(doc.regions().primary(), cursor_with_goal(29, 11)); // column 11 again
    doc.run(go(Up).by(2));
    assert_eq!(doc.regions().primary(), cursor_with_goal(11, 11));
}

#[test]
fn columns_count_chars() {
    // "héllo\n" is 7 bytes; "hé" is column 2, and so is "wö".
    assert_eq!(region_after("héllo\nwörld", Region::cursor(3), go(Down)), cursor_with_goal(10, 2));
    assert_eq!(region_after("héllo\nwörld", Region::cursor(10), go(Up)), cursor_with_goal(3, 2));
}

#[test]
fn there_is_no_line_past_the_first_or_last() {
    let text = "one\ntwo";
    assert_eq!(region_after(text, Region::cursor(2), go(Up)), Region::cursor(2));
    assert_eq!(region_after(text, Region::cursor(6), go(Down)), Region::cursor(6));
    // `by(n)` goes as far as there are lines.
    assert_eq!(region_after("a\nb\nc", Region::cursor(0), go(Down).by(10)), cursor_with_goal(4, 0));
}

#[test]
fn moving_sideways_forgets_the_goal() {
    let mut doc = doc_with("long line\nab\nlong line", &[8]);
    doc.run(go(Down)); // to the end of "ab", goal 8
    doc.run(go(Left)); // column 1, no goal
    doc.run(go(Down));
    assert_eq!(doc.regions().primary(), cursor_with_goal(14, 1));
}

#[test]
fn vertical_motion_takes_every_action() {
    let text = "hello\nworld\nagain";
    let sel = Region::cursor(2).with_goal(2);
    assert_eq!(region_after(text, sel, go(Down).extend()), Region::new(2, 8).with_goal(2));
    assert_eq!(region_after(text, sel, go(Down).select()), Region::new(2, 8).with_goal(2));
    // A selection moves from its head, without collapsing first.
    let selected = Region::new(0, 8).with_goal(2); // head on line 1
    assert_eq!(region_after(text, selected, go(Down)), cursor_with_goal(14, 2));
    // The goal belongs to the head: moving the anchor starts from its own
    // column and keeps no goal.
    assert_eq!(region_after(text, selected, go(Down).on(Anchor)), Region::new(6, 8));
    // on(End) here moves the head: it keeps the goal.
    assert_eq!(region_after(text, selected, go(Down).on(End)), Region::new(0, 14).with_goal(2));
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
        let boundaries = char_boundaries(&text);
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
            let want = Region { anchor: offset, head: offset, goal };
            prop_assert_eq!(doc.regions().primary(), want, "after {:?}", step);
        }
    }
}

#[test]
fn or_end_goes_to_the_edge_and_keeps_the_goal() {
    let text = "hello\nworld";
    // No line above or below: the edge of the text, as a vertical move.
    assert_eq!(region_after(text, Region::cursor(3), go(Up).or_end()), cursor_with_goal(0, 3));
    assert_eq!(region_after(text, Region::cursor(8), go(Down).or_end()), cursor_with_goal(11, 2));
    // So the way back finds the column again.
    let mut doc = doc_with(text, &[3]);
    doc.run(go(Up).or_end());
    doc.run(go(Down).or_end());
    assert_eq!(doc.regions().primary(), cursor_with_goal(9, 3));
    // It takes every action.
    assert_eq!(region_after(text, Region::cursor(3), go(Up).or_end().extend()), Region::new(3, 0).with_goal(3));
    // And it survives rules chained after it.
    assert_eq!(region_after(text, Region::cursor(8), go(Down).or_end().repeat(1).by(1)), cursor_with_goal(11, 2));
}

#[test]
fn or_end_only_acts_where_the_motion_fails() {
    // `by(5)` from line 1 moves one line: it didn't fail, so no edge.
    assert_eq!(region_after("a\nbcd", Region::cursor(4), go(Up).by(5).or_end()), cursor_with_goal(1, 2));
    // A repeat fails only if its first round does; then the edge.
    assert_eq!(region_after("a\nbcd", Region::cursor(4), go(Up).repeat(3).or_end()), cursor_with_goal(1, 2));
    assert_eq!(region_after("abc\nd", Region::cursor(2), go(Up).repeat(3).or_end()), cursor_with_goal(0, 2));
}

#[test]
fn a_vertical_move_of_the_anchor_gives_the_head_no_goal() {
    let text = "abcdefgh\nab\nabcdefgh";
    // The anchor at column 5 goes down onto the head, at the end of the
    // short line: the cursor there has no goal of the anchor's.
    let down_anchor = region_after(text, Region::new(5, 11), go(Down).on(Anchor));
    assert_eq!(down_anchor, Region::cursor(11));
    // So the next ↓ keeps the head's own column, 2.
    assert_eq!(region_after(text, down_anchor, go(Down)), cursor_with_goal(14, 2));
}
