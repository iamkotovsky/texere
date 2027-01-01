//! Changes as lines and columns: `line_edits_since`.

use proptest::sample::Index;

use super::*;
use crate::document::LineEdit;
use crate::text::{Position, Unit};

const UNITS: [Unit; 3] = [Unit::Bytes, Unit::Utf16, Unit::Chars];

fn measure(s: &str, unit: Unit) -> usize {
    match unit {
        Unit::Bytes => s.len(),
        Unit::Utf16 => s.encode_utf16().count(),
        Unit::Chars => s.chars().count(),
    }
}

/// The byte offset of `position` in `text`, as a language server finds
/// it: lines split at `\n`, the column counted in `unit` over every
/// char before it (a `\r` included). `None` if it isn't a char boundary.
fn model_offset(text: &str, position: Position, unit: Unit) -> Option<usize> {
    let line_start: usize = text.split('\n').take(position.line).map(|l| l.len() + 1).sum();
    let line = text.split('\n').nth(position.line)?;
    let bounds = line.char_indices().map(|(i, _)| i).chain([line.len()]);
    bounds.into_iter().find(|&i| measure(&line[..i], unit) == position.column).map(|i| line_start + i)
}

/// The position of byte `offset` in `text`, the column in `unit`.
fn model_position(text: &str, offset: usize, unit: Unit) -> Position {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    Position::new(text[..offset].matches('\n').count(), measure(&text[line_start..offset], unit))
}

/// `old` with `edits` applied one by one, each checked against the
/// text it meets, as a language server applies a `didChange`.
fn apply(old: &str, edits: &[LineEdit<'_>], unit: Unit) -> Result<String, TestCaseError> {
    let mut text = old.to_string();
    for edit in edits {
        let start = model_offset(&text, edit.start, unit);
        let old_end = model_offset(&text, edit.old_end, unit);
        prop_assert_eq!(start, Some(edit.range.start), "start of {:?} in {:?}", edit, text);
        prop_assert_eq!(old_end, Some(edit.range.end), "old end of {:?} in {:?}", edit, text);
        text.replace_range(edit.range.clone(), &edit.text);
        let new_end = edit.range.start + edit.text.len();
        prop_assert_eq!(model_position(&text, new_end, unit), edit.new_end, "new end of {:?}", edit);
    }
    Ok(text)
}

#[test]
fn an_edit_is_given_in_the_text_before_it() {
    let mut doc = TestDoc::from_str("ab\n🦀cd");
    let start = doc.version();
    doc.set_regions(Regions::new(1, 7)); // "b\n🦀"
    doc.run(insert("é"));
    let edits: Vec<LineEdit<'_>> = doc.line_edits_since(start, Unit::Utf16).unwrap().collect();
    assert_eq!(edits.len(), 1);
    let edit = &edits[0];
    assert_eq!(edit.range, 1..7);
    assert_eq!((edit.start, edit.old_end, edit.new_end), (Position::new(0, 1), Position::new(1, 2), Position::new(0, 2)));
    assert_eq!(edit.text, "é");
    // In bytes, for tree-sitter: 🦀 is 4 of them.
    let edit = doc.line_edits_since(start, Unit::Bytes).unwrap().next().unwrap();
    assert_eq!((edit.old_end, edit.new_end), (Position::new(1, 4), Position::new(0, 3)));
}

#[test]
fn several_cursors_give_edits_in_order_each_after_the_last() {
    let mut doc = TestDoc::from_str("a\nb\nc");
    let start = doc.version();
    doc.set_regions(Regions::from_regions(Region::cursor(0), [Region::cursor(2), Region::cursor(4)]));
    doc.run(insert("xy\n"));
    let edits: Vec<LineEdit<'_>> = doc.line_edits_since(start, Unit::Utf16).unwrap().collect();
    // Each in the text the ones before it left: line numbers grow.
    let starts: Vec<Position> = edits.iter().map(|e| e.start).collect();
    assert_eq!(starts, [Position::new(0, 0), Position::new(2, 0), Position::new(4, 0)]);
    assert_eq!(edits.iter().map(|e| e.range.start).collect::<Vec<_>>(), [0, 5, 10]);
}

#[test]
fn nothing_since_is_no_edits_and_a_lost_version_is_an_error() {
    let mut doc = TestDoc::from_str("abc");
    assert_eq!(doc.line_edits_since(doc.version(), Unit::Utf16).unwrap().count(), 0);
    let start = doc.version();
    doc.set_change_log_limit(0);
    type_text(&mut doc, "x");
    type_text(&mut doc, "y"); // the log keeps only this one now
    assert_eq!(doc.line_edits_since(start, Unit::Utf16).err(), Some(LogError::TooOld));
    let other = TestDoc::from_str("abc");
    assert_eq!(doc.line_edits_since(other.version(), Unit::Utf16).err(), Some(LogError::OtherDocument));
}

#[derive(Debug, Clone)]
enum Step {
    Type(String),
    Backspace,
    AddCursor(Index),
    Undo,
    Redo,
}

fn step() -> impl Strategy<Value = Step> {
    let text = prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n'), Just('\r')], 1..4);
    prop_oneof![
        3 => text.prop_map(|c| Step::Type(String::from_iter(c))),
        2 => Just(Step::Backspace),
        1 => any::<Index>().prop_map(Step::AddCursor),
        1 => Just(Step::Undo),
        1 => Just(Step::Redo),
    ]
}

proptest! {
    /// From every version seen, in every unit, the edits since it,
    /// applied one by one to the text of that version as a language
    /// server applies them (each position found in the text the edits
    /// before it left), give the text as it is now.
    #[test]
    fn line_edits_replay_every_version_to_now(
        start in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n'), Just('\r')], 0..12)
            .prop_map(String::from_iter),
        steps in prop::collection::vec(step(), 0..16),
    ) {
        let mut doc = TestDoc::from_str(&start);
        let mut seen = vec![(doc.version(), start.clone())];
        for s in &steps {
            match s {
                Step::Type(t) => { type_text(&mut doc, t); }
                Step::Backspace => { delete_backward(&mut doc); }
                Step::AddCursor(at) => {
                    let text = doc.text().to_string();
                    let bounds = crate::testing::char_boundaries(&text);
                    doc.add_cursor(bounds[at.index(bounds.len())]);
                }
                Step::Undo => { doc.undo(); }
                Step::Redo => { doc.redo(); }
            }
            seen.push((doc.version(), doc.text().to_string()));
        }
        let now = doc.text().to_string();
        for (version, text) in &seen {
            for unit in UNITS {
                let edits: Vec<LineEdit<'_>> = doc.line_edits_since(*version, unit).unwrap().collect();
                prop_assert_eq!(&apply(text, &edits, unit)?, &now, "from {:?} in {:?}", text, unit);
            }
        }
    }
}
