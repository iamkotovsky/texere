//! Columns in bytes, UTF-16 units and chars.

use proptest::prelude::*;

use super::*;
use crate::testing::char_boundaries;
use crate::text::{Position, Unit};

const UNITS: [Unit; 3] = [Unit::Bytes, Unit::Utf16, Unit::Chars];

/// `é` is 2 bytes, 1 UTF-16 unit, 1 char; `🦀` is 4 bytes, 2 units, 1
/// char.
#[test]
fn a_column_counts_in_the_unit_asked_for() {
    let tree = PieceTree::from_str("aé🦀b\n🦀");
    let at = |offset, unit| tree.position(offset, unit).unwrap();
    assert_eq!(at(7, Unit::Bytes), Position::new(0, 7)); // before b
    assert_eq!(at(7, Unit::Utf16), Position::new(0, 4));
    assert_eq!(at(7, Unit::Chars), Position::new(0, 3));
    assert_eq!(at(13, Unit::Utf16), Position::new(1, 2)); // the end
    assert_eq!(tree.offset_of(Position::new(0, 4), Unit::Utf16), Ok(7));
    assert_eq!(tree.offset_of(Position::new(0, 3), Unit::Chars), Ok(7));
    assert_eq!(tree.offset_of(Position::new(1, 2), Unit::Utf16), Ok(13));
    // Offsets are checked as everywhere.
    assert_eq!(tree.position(2, Unit::Utf16), Err(PositionError::NotCharBoundary(2)));
    assert_eq!(tree.position(14, Unit::Chars), Err(PositionError::OutOfBounds { offset: 14, len: 13 }));
}

#[test]
fn a_column_inside_a_char_or_past_the_line_is_an_error() {
    let tree = PieceTree::from_str("a🦀\nb");
    // Between the two halves of 🦀's surrogate pair, or inside its bytes.
    assert_eq!(tree.offset_of(Position::new(0, 2), Unit::Utf16), Err(PositionError::ColumnInsideChar { line: 0, column: 2 }));
    assert_eq!(tree.offset_of(Position::new(0, 3), Unit::Bytes), Err(PositionError::ColumnInsideChar { line: 0, column: 3 }));
    assert_eq!(tree.offset_of(Position::new(0, 4), Unit::Utf16), Err(PositionError::ColumnPastLineEnd { line: 0, column: 4 }));
    assert_eq!(tree.offset_of(Position::new(1, 2), Unit::Chars), Err(PositionError::ColumnPastLineEnd { line: 1, column: 2 }));
    assert_eq!(tree.offset_of(Position::new(2, 0), Unit::Chars), Err(PositionError::LineOutOfBounds { line: 2, line_count: 2 }));
}

#[test]
fn the_cr_of_a_crlf_is_a_column_except_for_offset_near() {
    let tree = PieceTree::from_str("ab\r\ncd");
    // Exact conversions count the `\r` (ADR 2), as tree-sitter does.
    assert_eq!(tree.position(3, Unit::Utf16), Ok(Position::new(0, 3)));
    assert_eq!(tree.offset_of(Position::new(0, 3), Unit::Utf16), Ok(3));
    // LSP ends the line before `\r\n`: at or past its end is before the `\r`.
    assert_eq!(tree.offset_near(Position::new(0, 2), Unit::Utf16), 2);
    assert_eq!(tree.offset_near(Position::new(0, 3), Unit::Utf16), 2);
    assert_eq!(tree.offset_near(Position::new(0, 99), Unit::Utf16), 2);
    // The last line has no `\n`, so a `\r` ending it is text.
    let tree = PieceTree::from_str("ab\r");
    assert_eq!(tree.offset_near(Position::new(0, 99), Unit::Utf16), 3);
}

#[test]
fn offset_near_snaps_as_lsp_says() {
    let tree = PieceTree::from_str("a🦀\nb");
    assert_eq!(tree.offset_near(Position::new(0, 2), Unit::Utf16), 1); // inside 🦀: its start
    assert_eq!(tree.offset_near(Position::new(0, 9), Unit::Chars), 5); // past the line: its end
    assert_eq!(tree.offset_near(Position::new(7, 0), Unit::Bytes), 7); // past the last line: the end
    assert_eq!(tree.offset_near(Position::new(1, 1), Unit::Chars), 7); // exact: exact
    assert_eq!(PieceTree::new().offset_near(Position::new(0, 3), Unit::Utf16), 0);
}

/// `s` measured in `unit`, the way the standard library counts.
fn measure(s: &str, unit: Unit) -> usize {
    match unit {
        Unit::Bytes => s.len(),
        Unit::Utf16 => s.encode_utf16().count(),
        Unit::Chars => s.chars().count(),
    }
}

proptest! {
    /// At every char boundary and in every unit, `position` gives the
    /// line and the column the `String` gives, and `offset_of` takes it
    /// back; every column in between (inside a char) is an error, as is
    /// one past the line, and `offset_near` snaps those to the char's
    /// start and the line's end. In a tree of one piece per char.
    #[test]
    fn columns_agree_with_the_string(
        text in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n'), Just('\r')], 0..30)
            .prop_map(String::from_iter)
    ) {
        let bounds = char_boundaries(&text);
        let cuts: Vec<usize> = bounds.iter().copied().filter(|&i| i > 0 && i < text.len()).collect();
        let tree = if text.is_empty() { PieceTree::new() } else { tree_with_cuts(&text, &cuts) };
        for unit in UNITS {
            for &offset in &bounds {
                let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
                let want = Position::new(text[..offset].matches('\n').count(), measure(&text[line_start..offset], unit));
                prop_assert_eq!(tree.position(offset, unit), Ok(want), "offset {} in {:?}", offset, unit);
                prop_assert_eq!(tree.offset_of(want, unit), Ok(offset));
                prop_assert_eq!(tree.offset_near(want, unit), offset_near_model(&text, want, unit));
            }
            // Every column of every line, one past the end included.
            for (line, content) in text.split('\n').enumerate() {
                for column in 0..=measure(content, unit) + 1 {
                    let position = Position::new(line, column);
                    let line_start: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
                    let exact = content.char_indices().map(|(i, _)| i).chain([content.len()])
                        .find(|&i| measure(&content[..i], unit) == column);
                    let got = tree.offset_of(position, unit);
                    match exact {
                        Some(i) => prop_assert_eq!(got, Ok(line_start + i)),
                        None if column > measure(content, unit) =>
                            prop_assert_eq!(got, Err(PositionError::ColumnPastLineEnd { line, column })),
                        None => prop_assert_eq!(got, Err(PositionError::ColumnInsideChar { line, column })),
                    }
                    prop_assert_eq!(tree.offset_near(position, unit), offset_near_model(&text, position, unit));
                }
            }
        }
    }
}

/// `offset_near` by hand: past the last line the end; on a line, its
/// text without the `\r` of a `\r\n`, and there the last char boundary
/// whose column is at most `position.column`.
fn offset_near_model(text: &str, position: Position, unit: Unit) -> usize {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(&content) = lines.get(position.line) else { return text.len() };
    let line_start: usize = lines[..position.line].iter().map(|l| l.len() + 1).sum();
    let broken = position.line + 1 < lines.len();
    let content = if broken { content.strip_suffix('\r').unwrap_or(content) } else { content };
    let bounds = content.char_indices().map(|(i, _)| i).chain([content.len()]);
    line_start + bounds.take_while(|&i| measure(&content[..i], unit) <= position.column).last().unwrap_or(0)
}
