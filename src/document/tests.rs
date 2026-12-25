use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::selection::Selection;

fn cursor(pos: usize) -> Selection {
    Selection::cursor(pos)
}

/// A document holding `text` with these selections, the first primary.
fn doc_with(text: &str, selections: &[Selection]) -> Document {
    let mut doc = Document::from_str(text);
    doc.set_selections(SelectionSet::new(selections[0], selections[1..].iter().copied()));
    doc
}

fn selections(doc: &Document) -> Vec<Selection> {
    doc.selections().iter().copied().collect()
}

#[test]
fn a_new_document_is_empty_with_a_cursor_at_0() {
    let doc = Document::new();
    assert_eq!(doc.text().to_string(), "");
    assert_eq!(selections(&doc), [cursor(0)]);
    assert!(!doc.history().can_undo());
}

#[test]
fn typing_at_two_cursors() {
    let mut doc = doc_with("ab cd", &[cursor(2), cursor(5)]);
    doc.insert("!");
    doc.insert("?");
    assert_eq!(doc.text().to_string(), "ab!? cd!?");
    assert_eq!(selections(&doc), [cursor(4), cursor(9)]);
}

#[test]
fn typing_replaces_a_selection() {
    let mut doc = doc_with("hello world", &[Selection::new(11, 6)]);
    let patch = doc.insert("there");
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(selections(&doc), [cursor(11)]);
    assert_eq!(patch.apply("hello world").unwrap(), "hello there"); // for others to follow
}

#[test]
fn undo_and_redo_restore_text_and_selections() {
    let mut doc = doc_with("hello world", &[Selection::new(6, 11)]);
    doc.insert("there");
    doc.break_group(); // two steps
    doc.insert("!");

    let undone = doc.undo().unwrap();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there".into(), vec![cursor(11)]));
    assert_eq!(undone.apply("hello there!").unwrap(), "hello there");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![Selection::new(6, 11)]));
    assert_eq!(doc.undo(), None);

    let redone = doc.redo().unwrap();
    assert_eq!(doc.text().to_string(), "hello there");
    assert_eq!(redone.apply("hello world").unwrap(), "hello there");
    doc.redo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello there!".into(), vec![cursor(12)]));
    assert_eq!(doc.redo(), None);
}

#[test]
fn typing_nothing_at_cursors_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(1)]);
    doc.insert("");
    assert!(!doc.history().can_undo());
    // But typing nothing over a selection deletes it.
    let mut doc = doc_with("ab", &[Selection::new(0, 1)]);
    doc.insert("");
    assert_eq!(doc.text().to_string(), "b");
    assert!(doc.history().can_undo());
}

#[test]
fn backspace_deletes_a_char_before_every_cursor_and_every_selection() {
    // "ab|c [de]f|"
    let mut doc = doc_with("abc def", &[cursor(2), Selection::new(4, 6), cursor(7)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "ac ");
    assert_eq!(selections(&doc), [cursor(1), cursor(3)]);
}

#[test]
fn delete_removes_a_char_after_every_cursor_and_every_selection() {
    // "|ab [cd]ef|": the cursor at the end has nothing after it.
    let mut doc = doc_with("ab cdef", &[cursor(0), Selection::new(3, 5), cursor(7)]);
    doc.delete_forward();
    assert_eq!(doc.text().to_string(), "b ef");
    assert_eq!(selections(&doc), [cursor(0), cursor(2), cursor(4)]);
}

#[test]
fn a_char_is_deleted_whole() {
    // "aé🦀|": backspace removes the 4 bytes of 🦀, delete the 2 of é.
    let mut doc = doc_with("aé🦀", &[cursor(7)]);
    doc.delete_backward();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("aé".into(), vec![cursor(3)]));
    let mut doc = doc_with("aé🦀", &[cursor(1)]);
    doc.delete_forward();
    assert_eq!(doc.text().to_string(), "a🦀");
}

#[test]
fn neighbouring_cursors_both_delete() {
    // "ab|c|d": the ranges 1..2 and 2..3 touch.
    let mut doc = doc_with("abcd", &[cursor(2), cursor(3)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "ad");
    assert_eq!(selections(&doc), [cursor(1)]); // they met and merged
}

#[test]
fn deleting_nothing_is_not_a_step() {
    let mut doc = doc_with("ab", &[cursor(0)]);
    doc.delete_backward();
    let mut at_end = doc_with("ab", &[cursor(2)]);
    at_end.delete_forward();
    assert!(!doc.history().can_undo() && !at_end.history().can_undo());
    assert_eq!(doc.text().to_string(), "ab");
}

#[test]
fn undo_brings_deleted_text_back() {
    let mut doc = doc_with("hello world", &[cursor(5), cursor(11)]);
    doc.delete_backward();
    assert_eq!(doc.text().to_string(), "hell worl");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello world".into(), vec![cursor(5), cursor(11)]));
}

// ---- undo steps ----

#[test]
fn a_typed_word_is_one_step() {
    let mut doc = Document::new();
    for letter in ["w", "o", "r", "d"] {
        doc.insert(letter);
    }
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), (String::new(), vec![cursor(0)]));
    assert!(!doc.history().can_undo());
}

#[test]
fn backspaces_in_a_row_are_one_step() {
    let mut doc = doc_with("hello", &[cursor(5)]);
    for _ in 0..3 {
        doc.delete_backward();
    }
    assert_eq!(doc.text().to_string(), "he");
    doc.undo();
    assert_eq!((doc.text().to_string(), selections(&doc)), ("hello".into(), vec![cursor(5)]));
}

#[test]
fn a_new_kind_of_edit_starts_a_new_step() {
    let mut doc = Document::new();
    doc.insert("ab");
    doc.insert("c");
    doc.delete_backward();
    doc.delete_forward(); // nothing after the cursor: no step at all
    doc.undo();
    assert_eq!(doc.text().to_string(), "abc");
    doc.undo();
    assert_eq!(doc.text().to_string(), "");
}

#[test]
fn a_paste_is_a_step_of_its_own() {
    let mut doc = Document::new();
    doc.insert("a");
    doc.paste("BIG");
    doc.paste("BIG");
    doc.insert("b");
    let mut texts = vec![doc.text().to_string()];
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    assert_eq!(texts, ["aBIGBIGb", "aBIGBIG", "aBIG", "a", ""]);
}

#[test]
fn moving_the_cursor_starts_a_new_step() {
    let mut doc = doc_with("ab", &[cursor(2)]);
    doc.insert("x");
    doc.set_selections(SelectionSet::single(cursor(0))); // a click
    doc.insert("y");
    doc.undo();
    assert_eq!(doc.text().to_string(), "abx");
}

#[test]
fn break_group_and_undo_close_the_step() {
    let mut doc = Document::new();
    doc.insert("a");
    doc.break_group(); // a pause
    doc.insert("b");
    doc.undo();
    assert_eq!(doc.text().to_string(), "a");
    doc.redo();
    doc.insert("c"); // after redo: a new step
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
}

// ---- selections from outside ----

#[test]
fn positions_from_outside_are_snapped() {
    // "aé🦀" (boundaries 0, 1, 3, 7): 2 is inside é, 5 inside 🦀.
    let mut doc = Document::from_str("aé🦀");
    doc.set_selections(SelectionSet::new(Selection::new(2, 99), [cursor(0)]));
    assert_eq!(selections(&doc), [cursor(0), Selection::new(1, 7)]);
    assert_eq!(doc.selections().primary(), Selection::new(1, 7));
}

#[test]
fn selections_that_meet_after_snapping_merge() {
    let mut doc = Document::from_str("ab");
    doc.set_selections(SelectionSet::new(cursor(5), [cursor(9)])); // both past the end
    assert_eq!(selections(&doc), [cursor(2)]);
}

#[test]
fn an_added_cursor_becomes_the_primary() {
    let mut doc = doc_with("ab cd ef", &[cursor(0)]);
    doc.add_cursor(4);
    doc.add_cursor(99);
    assert_eq!(selections(&doc), [cursor(0), cursor(4), cursor(8)]);
    assert_eq!(doc.selections().primary(), cursor(8));
    doc.insert("!");
    assert_eq!(doc.text().to_string(), "!ab c!d ef!");
}

#[test]
fn a_cursor_added_inside_a_selection_merges_into_it() {
    let mut doc = doc_with("hello", &[Selection::new(1, 4), cursor(5)]);
    doc.add_cursor(2);
    assert_eq!(selections(&doc), [Selection::new(1, 4), cursor(5)]);
    assert_eq!(doc.selections().primary(), Selection::new(1, 4)); // the merged one
}

// ---- moving by chars ----

#[test]
fn arrows_move_a_cursor_by_one_char() {
    let mut doc = doc_with("aé🦀", &[cursor(3)]);
    doc.move_left(false);
    assert_eq!(selections(&doc), [cursor(1)]);
    doc.move_right(false);
    doc.move_right(false);
    assert_eq!(selections(&doc), [cursor(7)]); // 🦀 is passed whole
}

#[test]
fn a_cursor_at_an_edge_stays() {
    let mut doc = doc_with("ab", &[cursor(0), cursor(2)]);
    doc.move_left(false);
    assert_eq!(selections(&doc), [cursor(0), cursor(1)]);
    let mut doc = doc_with("ab", &[cursor(2)]);
    doc.move_right(false);
    assert_eq!(selections(&doc), [cursor(2)]);
}

#[test]
fn an_arrow_collapses_a_selection_to_its_side() {
    for selection in [Selection::new(1, 4), Selection::new(4, 1)] {
        let mut doc = doc_with("hello", &[selection]);
        doc.move_left(false);
        assert_eq!(selections(&doc), [cursor(1)]);
        let mut doc = doc_with("hello", &[selection]);
        doc.move_right(false);
        assert_eq!(selections(&doc), [cursor(4)]);
    }
}

#[test]
fn shift_arrows_move_the_head_and_keep_the_anchor() {
    let mut doc = doc_with("hello", &[cursor(2)]);
    doc.move_right(true);
    doc.move_right(true);
    assert_eq!(selections(&doc), [Selection::new(2, 4)]);
    doc.move_left(true);
    doc.move_left(true);
    doc.move_left(true);
    assert_eq!(selections(&doc), [Selection::new(2, 1)]); // past the anchor: now backward
}

#[test]
fn cursors_that_meet_merge() {
    let mut doc = doc_with("ab", &[cursor(0), cursor(1)]);
    doc.move_left(false);
    assert_eq!(selections(&doc), [cursor(0)]);
    // Selections grown towards each other only touch: they stay apart.
    let mut doc = doc_with("ab", &[cursor(1), cursor(2)]);
    doc.move_left(true);
    assert_eq!(selections(&doc), [Selection::new(1, 0), Selection::new(2, 1)]);
}

#[test]
fn moving_between_edits_starts_a_new_undo_step() {
    let mut doc = Document::from_str("ab");
    doc.move_right(false);
    doc.insert("x");
    doc.move_right(false);
    doc.insert("y");
    doc.undo();
    assert_eq!(doc.text().to_string(), "axb");
}

// ---- moving by lines ----

const LINES: &str = "a long line\nshort\nanother long line";

#[test]
fn a_cursor_comes_back_to_its_column_after_a_short_line() {
    let mut doc = doc_with(LINES, &[cursor(11)]); // end of line 0, column 11
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(17).with_goal(11)]); // the end of "short"
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(18 + 11).with_goal(11)]); // column 11 again
    doc.move_up(false);
    doc.move_up(false);
    assert_eq!(selections(&doc), [cursor(11).with_goal(11)]);
}

#[test]
fn columns_are_counted_in_chars() {
    // "aé|b": column 2 (3 bytes in); below, column 2 is "xy|z".
    let mut doc = doc_with("aéb\nxyz", &[cursor(3)]);
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(5 + 2).with_goal(2)]);
    doc.move_up(false);
    assert_eq!(selections(&doc), [cursor(3).with_goal(2)]);
}

#[test]
fn past_the_first_or_last_line_goes_to_the_text_edge_and_keeps_the_goal() {
    let mut doc = doc_with("abc\ndef", &[cursor(2)]);
    doc.move_up(false);
    assert_eq!(selections(&doc), [cursor(0).with_goal(2)]);
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(6).with_goal(2)]); // back in column 2
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(7).with_goal(2)]);
}

#[test]
fn an_empty_last_line_is_a_line() {
    let mut doc = doc_with("ab\n", &[cursor(1)]);
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(3).with_goal(1)]);
}

#[test]
fn a_vertical_arrow_collapses_a_selection_from_its_side() {
    // "ab[c\nde]f\nghi": up starts at column 2 of line 0, down at column 2 of line 1.
    let mut doc = doc_with("abc\ndef\nghi", &[Selection::new(2, 6)]);
    doc.move_up(false);
    assert_eq!(selections(&doc), [cursor(0).with_goal(2)]);
    let mut doc = doc_with("abc\ndef\nghi", &[Selection::new(2, 6)]);
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(10).with_goal(2)]);
}

#[test]
fn shift_down_selects_lines() {
    let mut doc = doc_with(LINES, &[cursor(2)]);
    doc.move_down(true);
    doc.move_down(true);
    assert_eq!(selections(&doc), [Selection::new(2, 20).with_goal(2)]);
}

#[test]
fn other_moves_and_edits_forget_the_goal() {
    let mut doc = doc_with(LINES, &[cursor(11)]);
    doc.move_down(false);
    doc.move_left(false);
    assert_eq!(selections(&doc), [cursor(16)]);
    doc.move_down(false);
    assert_eq!(selections(&doc), [cursor(18 + 4).with_goal(4)]); // the column it had, not 11
    doc.insert("X");
    assert_eq!(selections(&doc), [cursor(23)]);
}

/// Text with many lines: newlines, a few ASCII letters, and any char
/// now and then (multi-byte ones included). `text()` alone almost never
/// makes a `\n`.
fn lines_text(max: usize) -> impl Strategy<Value = String> {
    let c = prop_oneof![2 => Just('\n'), 3 => prop::char::range('a', 'c'), 1 => any::<char>()];
    prop::collection::vec(c, 0..=max).prop_map(String::from_iter)
}

// ---- Home, End ----

#[test]
fn home_and_end_go_to_the_line_edges() {
    // Cursors on lines 0 and 1 of "ab cd\nef gh".
    let mut doc = doc_with("ab cd\nef gh", &[cursor(3), cursor(8)]);
    doc.move_line_end(false);
    assert_eq!(selections(&doc), [cursor(5), cursor(11)]); // before the \n, and the text end
    doc.move_line_start(false);
    assert_eq!(selections(&doc), [cursor(0), cursor(6)]);
}

#[test]
fn shift_home_and_end_select_to_the_line_edges() {
    let mut doc = doc_with("ab cd\nef", &[cursor(3)]);
    doc.move_line_start(true);
    assert_eq!(selections(&doc), [Selection::new(3, 0)]);
    doc.move_line_end(true);
    assert_eq!(selections(&doc), [Selection::new(3, 5)]);
}

#[test]
fn home_collapses_a_selection_at_the_line_start() {
    // "a[b\ncd]": the head is on line 1, so Home goes to its start.
    let mut doc = doc_with("ab\ncd", &[Selection::new(1, 5)]);
    doc.move_line_start(false);
    assert_eq!(selections(&doc), [cursor(3)]);
}

#[test]
fn text_start_and_end_bring_all_cursors_together() {
    let mut doc = doc_with("ab\ncd", &[cursor(1), cursor(4)]);
    doc.move_text_end(false);
    assert_eq!(selections(&doc), [cursor(5)]);
    let mut doc = doc_with("ab\ncd", &[cursor(1), cursor(4)]);
    doc.move_text_start(true); // anchors stay: two selections, which overlap and merge
    assert_eq!(selections(&doc), [Selection::new(4, 0)]);
}

#[test]
fn home_and_end_forget_the_goal() {
    let mut doc = doc_with("abcd\nab", &[cursor(4)]);
    doc.move_down(false); // goal 4, at the end of "ab"
    doc.move_line_start(false);
    assert_eq!(selections(&doc), [cursor(5)]);
}

/// Type `text` one char at a time, as keystrokes.
fn type_chars(doc: &mut Document, text: &str) {
    for c in text.chars() {
        doc.insert(c.encode_utf8(&mut [0; 4]));
    }
}

/// The texts undo goes through, from now back to the first version.
fn undo_all(doc: &mut Document) -> Vec<String> {
    let mut texts = vec![doc.text().to_string()];
    while doc.undo().is_some() {
        texts.push(doc.text().to_string());
    }
    texts
}

#[test]
fn whitespace_after_a_word_starts_a_new_step() {
    let mut doc = Document::new();
    type_chars(&mut doc, "hello  big\nworld");
    // A run of spaces stays together; a newline is whitespace too.
    assert_eq!(undo_all(&mut doc), ["hello  big\nworld", "hello  big", "hello", ""]);
}

#[test]
fn a_typed_text_starting_with_whitespace_is_a_boundary_too() {
    let mut doc = Document::new();
    doc.insert("ab");
    doc.insert(" cd"); // e.g. from an input method
    assert_eq!(undo_all(&mut doc), ["ab cd", "ab", ""]);
}

#[test]
fn a_step_holds_at_most_max_group_edits() {
    let mut doc = Document::new();
    type_chars(&mut doc, &"a".repeat(MAX_GROUP_EDITS * 2 + 1));
    let lengths: Vec<usize> = undo_all(&mut doc).iter().map(String::len).collect();
    let max = MAX_GROUP_EDITS;
    assert_eq!(lengths, [2 * max + 1, 2 * max, max, 0]);
    // Holding Backspace down, too.
    let mut doc = doc_with(&"a".repeat(max + 5), &[cursor(max + 5)]);
    for _ in 0..max + 5 {
        doc.delete_backward();
    }
    assert_eq!(undo_all(&mut doc).len(), 3); // "", 5 left, all back
}

#[test]
fn saving_marks_the_text_unmodified_and_undo_comes_back_to_it() {
    let mut doc = Document::from_str("ab");
    assert!(!doc.is_modified()); // just opened
    doc.move_text_end(false);
    type_chars(&mut doc, "cd");
    assert!(doc.is_modified());
    doc.mark_saved();
    assert!(!doc.is_modified());
    type_chars(&mut doc, "ef"); // same word, but a new step after a save
    assert!(doc.is_modified());
    doc.undo();
    assert_eq!(doc.text().to_string(), "abcd");
    assert!(!doc.is_modified());
    doc.undo();
    assert_eq!(doc.text().to_string(), "ab");
    assert!(doc.is_modified()); // the opened text, but not the saved one
}

#[test]
fn a_small_history_limit_keeps_the_newest_steps() {
    let mut doc = Document::new();
    doc.set_history_limit(0);
    type_chars(&mut doc, "one two three");
    assert_eq!(undo_all(&mut doc), ["one two three", "one two"]);
}

#[derive(Debug, Clone)]
enum Action {
    /// Type this text.
    Insert(String),
    /// Paste this text.
    Paste(String),
    /// A pause: close the undo step.
    BreakGroup,
    /// Put the selections here, as clicks would: anywhere, even inside
    /// a char or past the end.
    Select(Vec<(Index, Index, bool)>),
    /// Add a cursor here (anywhere, as `Select`).
    AddCursor(Index),
    /// An arrow key: left or right, extending or not.
    Move { left: bool, extend: bool },
    /// An up or down arrow, extending or not.
    Vertical { up: bool, extend: bool },
    /// Home, End, ctrl+Home, ctrl+End (`to` 0..4), extending or not.
    Jump { to: u8, extend: bool },
    /// Backspace.
    DeleteBackward,
    /// The Delete key.
    DeleteForward,
    Undo,
    Redo,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => lines_text(3).prop_map(Action::Insert),
        1 => lines_text(3).prop_map(Action::Paste),
        1 => Just(Action::BreakGroup),
        1 => prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..5).prop_map(Action::Select),
        1 => any::<Index>().prop_map(Action::AddCursor),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(left, extend)| Action::Move { left, extend }),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(up, extend)| Action::Vertical { up, extend }),
        1 => (0..4u8, any::<bool>()).prop_map(|(to, extend)| Action::Jump { to, extend }),
        1 => Just(Action::DeleteBackward),
        1 => Just(Action::DeleteForward),
        1 => Just(Action::Undo),
        1 => Just(Action::Redo),
    ]
}

/// Selections picked by `picks` the way a click would: any offset up to
/// a little past the end of `text`, inside a char or not.
fn pick_selections(text: &str, picks: &[(Index, Index, bool)]) -> SelectionSet {
    let mut all = picks.iter().map(|(a, h, is_cursor)| {
        let anchor = a.index(text.len() + 3);
        Selection::new(anchor, if *is_cursor { anchor } else { h.index(text.len() + 3) })
    });
    let primary = all.next().unwrap();
    SelectionSet::new(primary, all)
}

/// `text` with every selection replaced by `typed`, done by hand on a
/// `String`, back to front so earlier ranges stay put.
fn typed_by_hand(text: &str, selections: &SelectionSet, typed: &str) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        out.replace_range(s.range(), typed);
    }
    out
}

/// `text` after Backspace (`backward`) or Delete, done by hand: every
/// selection's text goes, and the char before (after) every cursor.
fn deleted_by_hand(text: &str, selections: &SelectionSet, backward: bool) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        let range = match (s.is_cursor(), backward) {
            (false, _) => s.range(),
            (true, true) => s.head - text[..s.head].chars().next_back().map_or(0, char::len_utf8)..s.head,
            (true, false) => s.head..s.head + text[s.head..].chars().next().map_or(0, char::len_utf8),
        };
        out.replace_range(range, "");
    }
    out
}

/// `selections` after an arrow key, worked out by hand on the `String`.
fn moved_by_hand(text: &str, selections: &SelectionSet, left: bool, extend: bool) -> SelectionSet {
    let step = |pos: usize| {
        if left {
            pos - text[..pos].chars().next_back().map_or(0, char::len_utf8)
        } else {
            pos + text[pos..].chars().next().map_or(0, char::len_utf8)
        }
    };
    selections.transform(|s| match (extend, s.is_cursor(), left) {
        (true, _, _) => Selection::new(s.anchor, step(s.head)),
        (false, true, _) => cursor(step(s.head)),
        (false, false, true) => cursor(s.start()),
        (false, false, false) => cursor(s.end()),
    })
}

/// `selections` after an up or down arrow, worked out by hand on the
/// `String`: lines from `split('\n')`, columns as char counts.
fn vertical_by_hand(text: &str, selections: &SelectionSet, up: bool, extend: bool) -> SelectionSet {
    let lines: Vec<&str> = text.split('\n').collect();
    let starts: Vec<usize> = lines.iter().scan(0, |at, l| { let s = *at; *at += l.len() + 1; Some(s) }).collect();
    let line_of = |pos: usize| text[..pos].matches('\n').count();
    let column_of = |pos: usize| text[starts[line_of(pos)]..pos].chars().count();
    let at_column = |line: usize, col: usize| {
        starts[line] + lines[line].chars().take(col).map(char::len_utf8).sum::<usize>()
    };
    selections.transform(|s| {
        let from = if extend || s.is_cursor() { s.head } else if up { s.start() } else { s.end() };
        let goal = if from == s.head { s.goal } else { None }.unwrap_or(column_of(from));
        let line = line_of(from);
        let target = if up {
            if line == 0 { 0 } else { at_column(line - 1, goal) }
        } else if line + 1 < lines.len() {
            at_column(line + 1, goal)
        } else {
            text.len()
        };
        Selection::new(if extend { s.anchor } else { target }, target).with_goal(goal)
    })
}

/// `selections` after Home, End, ctrl+Home or ctrl+End (`to` 0..4),
/// worked out by hand on the `String`.
fn jumped_by_hand(text: &str, selections: &SelectionSet, to: u8, extend: bool) -> SelectionSet {
    selections.transform(|s| {
        let head = match to {
            0 => text[..s.head].rfind('\n').map_or(0, |i| i + 1),
            1 => text[s.head..].find('\n').map_or(text.len(), |i| s.head + i),
            2 => 0,
            _ => text.len(),
        };
        Selection::new(if extend { s.anchor } else { head }, head)
    })
}

/// The model of the history: every version of the text, the selections
/// before and after each step, and which kind of edit may still join
/// the last step.
struct Model {
    versions: Vec<String>,
    /// steps[i]: the selections before and after versions[i] → versions[i + 1].
    steps: Vec<(SelectionSet, SelectionSet)>,
    at: usize,
    open: Option<&'static str>,
    /// Edits in the open step.
    count: usize,
    /// Did the last typed text end with whitespace?
    typed_whitespace: bool,
}

impl Model {
    /// An edit of `kind` took the text from the current version to `new`
    /// (`changed`: it was recorded), the selections from `before` to
    /// `after`. It joins the last step when that is open for `kind` and
    /// not full, nothing was undone, and the selections continue.
    fn edit(&mut self, kind: &'static str, changed: bool, new: String, before: SelectionSet, after: SelectionSet) {
        if !changed {
            return;
        }
        let joins = kind != "paste"
            && self.open == Some(kind)
            && self.count < MAX_GROUP_EDITS
            && self.at > 0
            && self.at + 1 == self.versions.len()
            && self.steps[self.at - 1].1 == before;
        if joins {
            self.versions[self.at] = new;
            self.steps[self.at - 1].1 = after;
            self.count += 1;
        } else {
            self.versions.truncate(self.at + 1);
            self.steps.truncate(self.at);
            self.versions.push(new);
            self.steps.push((before, after));
            self.at += 1;
            self.count = 1;
        }
        self.open = Some(kind);
    }
}

proptest! {
    /// Typing, pasting, deleting, selecting, pauses, undo and redo,
    /// against the model. Every returned patch takes the previous text to
    /// the new one.
    #[test]
    fn the_document_agrees_with_a_model(start in lines_text(12), actions in prop::collection::vec(action(), 0..30)) {
        let mut doc = Document::from_str(&start);
        let mut model = Model {
            versions: vec![start.clone()],
            steps: Vec::new(),
            at: 0,
            open: None,
            count: 0,
            typed_whitespace: false,
        };
        for action in actions {
            let old = doc.text().to_string();
            let before = doc.selections().clone();
            match action {
                Action::Insert(ref typed) | Action::Paste(ref typed) => {
                    let paste = matches!(action, Action::Paste(_));
                    let patch = if paste { doc.paste(typed) } else { doc.insert(typed) };
                    let new = typed_by_hand(&old, &before, typed);
                    prop_assert_eq!(patch.apply(&old).unwrap(), new.clone());
                    for s in doc.selections().iter() {
                        prop_assert!(s.is_cursor());
                        prop_assert_eq!(&new[s.head - typed.len()..s.head], typed.as_str());
                    }
                    let changed = new != old || before.iter().any(|s| !s.is_cursor());
                    // A word boundary closes the step before typing.
                    if !paste && !typed.is_empty() {
                        if typed.starts_with(char::is_whitespace) && !model.typed_whitespace {
                            model.open = None;
                        }
                        model.typed_whitespace = typed.ends_with(char::is_whitespace);
                    }
                    let kind = if paste { "paste" } else { "typing" };
                    model.edit(kind, changed, new, before, doc.selections().clone());
                }
                Action::DeleteBackward | Action::DeleteForward => {
                    let backward = matches!(action, Action::DeleteBackward);
                    let patch = if backward { doc.delete_backward() } else { doc.delete_forward() };
                    let new = deleted_by_hand(&old, &before, backward);
                    prop_assert_eq!(patch.apply(&old).unwrap(), new.clone());
                    prop_assert!(doc.selections().iter().all(|s| s.is_cursor()));
                    let kind = if backward { "backward" } else { "forward" };
                    model.edit(kind, new != old, new, before, doc.selections().clone());
                }
                Action::Select(picks) => doc.set_selections(pick_selections(&old, &picks)),
                Action::AddCursor(pos) => {
                    let pos = pos.index(old.len() + 3);
                    doc.add_cursor(pos);
                    let snapped = (0..=pos.min(old.len())).rev().find(|&i| old.is_char_boundary(i)).unwrap();
                    prop_assert!(doc.selections().primary().range().contains(&snapped) || doc.selections().primary().end() == snapped);
                }
                Action::Move { left, extend } => {
                    if left { doc.move_left(extend) } else { doc.move_right(extend) }
                    prop_assert_eq!(doc.selections(), &moved_by_hand(&old, &before, left, extend));
                }
                Action::Vertical { up, extend } => {
                    if up { doc.move_up(extend) } else { doc.move_down(extend) }
                    prop_assert_eq!(doc.selections(), &vertical_by_hand(&old, &before, up, extend));
                }
                Action::Jump { to, extend } => {
                    match to {
                        0 => doc.move_line_start(extend),
                        1 => doc.move_line_end(extend),
                        2 => doc.move_text_start(extend),
                        _ => doc.move_text_end(extend),
                    }
                    prop_assert_eq!(doc.selections(), &jumped_by_hand(&old, &before, to, extend));
                }
                Action::BreakGroup => {
                    doc.break_group();
                    model.open = None;
                }
                Action::Undo => {
                    let patch = doc.undo();
                    model.open = None;
                    prop_assert_eq!(patch.is_some(), model.at > 0);
                    if let Some(patch) = patch {
                        model.at -= 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at].0);
                    }
                }
                Action::Redo => {
                    let patch = doc.redo();
                    model.open = None;
                    prop_assert_eq!(patch.is_some(), model.at + 1 < model.versions.len());
                    if let Some(patch) = patch {
                        model.at += 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at - 1].1);
                    }
                }
            }
            prop_assert_eq!(doc.text().to_string(), model.versions[model.at].clone());
            for s in doc.selections().iter() {
                prop_assert!(s.end() <= doc.text().len() && doc.text().is_char_boundary(s.start()) && doc.text().is_char_boundary(s.end()));
            }
        }
    }
}
