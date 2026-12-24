//! Tests for the piece table.

use super::*;

#[test]
fn empty_document() {
    let table = PieceTable::new();
    table.check_invariants();
    assert!(table.is_empty());
    assert_eq!(table.len(), 0);
    assert_eq!(table.chunks().count(), 0);
    assert_eq!(table.to_string(), "");
}

#[test]
fn from_str_is_one_piece() {
    let table = PieceTable::from_str("hello world");
    table.check_invariants();
    assert_eq!(table.len(), 11);
    assert_eq!(table.chunks().collect::<Vec<_>>(), ["hello world"]);
    assert_eq!(table.to_string(), "hello world");
}

#[test]
fn multibyte_text() {
    let table = PieceTable::from_str("aé🦀\r\n");
    table.check_invariants();
    assert_eq!(table.len(), 1 + 2 + 4 + 2);
    assert_eq!(table.to_string(), "aé🦀\r\n");
}

// ---- insert ----

/// The pieces as strings: shows the table's structure, not just its text.
fn chunks(table: &PieceTable) -> Vec<&str> {
    table.check_invariants();
    table.chunks().collect()
}

#[test]
fn insert_into_empty_document() {
    let mut table = PieceTable::new();
    table.insert(0, "abc").unwrap();
    assert_eq!(chunks(&table), ["abc"]);
}

#[test]
fn insert_at_start_middle_and_end() {
    let mut table = PieceTable::from_str("hello world");
    table.insert(5, ",").unwrap(); // middle: splits the piece
    assert_eq!(chunks(&table), ["hello", ",", " world"]);
    table.insert(0, "> ").unwrap(); // start
    assert_eq!(chunks(&table), ["> ", "hello", ",", " world"]);
    table.insert(table.len(), "!").unwrap(); // end
    assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);
    assert_eq!(table.len(), 15);
}

#[test]
fn typing_extends_the_last_piece() {
    let mut table = PieceTable::from_str("ab");
    table.insert(1, "x").unwrap();
    table.insert(2, "y").unwrap();
    table.insert(3, "z").unwrap();
    assert_eq!(chunks(&table), ["a", "xyz", "b"]);
}

#[test]
fn typing_elsewhere_makes_a_new_piece() {
    let mut table = PieceTable::from_str("ab");
    table.insert(1, "x").unwrap();
    table.insert(0, "y").unwrap(); // not right after "x"
    assert_eq!(chunks(&table), ["y", "a", "x", "b"]);
}

#[test]
fn insert_next_to_multibyte_chars() {
    let mut table = PieceTable::from_str("é🦀");
    table.insert(2, "|").unwrap(); // between é (0..2) and 🦀 (2..6)
    assert_eq!(chunks(&table), ["é", "|", "🦀"]);
}

#[test]
fn inserting_empty_text_changes_nothing() {
    let mut table = PieceTable::from_str("abc");
    table.insert(1, "").unwrap();
    assert_eq!(chunks(&table), ["abc"]);
}

#[test]
fn insert_out_of_bounds_is_an_error() {
    let mut table = PieceTable::from_str("abc");
    let err = table.insert(4, "x");
    assert_eq!(err, Err(PositionError::OutOfBounds { offset: 4, len: 3 }));
    // The offset is checked even for empty text.
    let err = table.insert(4, "");
    assert_eq!(err, Err(PositionError::OutOfBounds { offset: 4, len: 3 }));
    assert_eq!(chunks(&table), ["abc"]);
}

#[test]
fn insert_inside_a_char_is_an_error() {
    let mut table = PieceTable::from_str("é"); // bytes 0..2
    assert_eq!(table.insert(1, "x"), Err(PositionError::NotCharBoundary(1)));
    assert_eq!(chunks(&table), ["é"]);
}

// ---- delete ----

#[test]
fn delete_inside_one_piece() {
    let mut table = PieceTable::from_str("hello");
    table.delete(1..3).unwrap();
    assert_eq!(chunks(&table), ["h", "lo"]);
}

#[test]
fn delete_a_whole_piece() {
    let mut table = PieceTable::from_str("hello world");
    table.insert(5, ",").unwrap(); // [hello][,][ world]
    table.delete(5..6).unwrap();
    assert_eq!(chunks(&table), ["hello", " world"]);
}

#[test]
fn delete_across_pieces() {
    let mut table = PieceTable::from_str("hello world");
    table.insert(5, ",").unwrap();
    table.insert(0, "> ").unwrap();
    table.insert(table.len(), "!").unwrap();
    assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);

    table.delete(3..10).unwrap(); // "ello, w"
    assert_eq!(chunks(&table), ["> ", "h", "orld", "!"]);
    assert_eq!(table.len(), 8);
}

#[test]
fn delete_prefix_and_suffix() {
    let mut table = PieceTable::from_str("abcdef");
    table.delete(0..2).unwrap();
    assert_eq!(chunks(&table), ["cdef"]);
    table.delete(2..4).unwrap();
    assert_eq!(chunks(&table), ["cd"]);
}

#[test]
fn delete_everything() {
    let mut table = PieceTable::from_str("ab");
    table.insert(1, "x").unwrap();
    table.delete(0..3).unwrap();
    assert_eq!(chunks(&table), Vec::<&str>::new());
    assert!(table.is_empty());
}

#[test]
fn deleting_an_empty_range_changes_nothing() {
    let mut table = PieceTable::from_str("abc");
    table.delete(1..1).unwrap();
    assert_eq!(chunks(&table), ["abc"]);
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn delete_errors() {
    let mut table = PieceTable::from_str("é!"); // é = 0..2, ! = 2..3
    assert_eq!(
        table.delete(2..1),
        Err(PositionError::ReversedRange { start: 2, end: 1 })
    );
    assert_eq!(
        table.delete(0..4),
        Err(PositionError::OutOfBounds { offset: 4, len: 3 })
    );
    assert_eq!(table.delete(1..3), Err(PositionError::NotCharBoundary(1)));
    assert_eq!(table.delete(0..1), Err(PositionError::NotCharBoundary(1)));
    assert_eq!(chunks(&table), ["é!"]);
}

// ---- slicing ----

/// "> hello, world!" as [> ][hello][,][ world][!]
fn five_pieces() -> PieceTable {
    let mut table = PieceTable::from_str("hello world");
    table.insert(5, ",").unwrap();
    table.insert(0, "> ").unwrap();
    table.insert(table.len(), "!").unwrap();
    assert_eq!(chunks(&table), ["> ", "hello", ",", " world", "!"]);
    table
}

fn chunks_in(table: &PieceTable, range: Range<usize>) -> Vec<&str> {
    table.chunks_in(range).unwrap().collect()
}

#[test]
fn chunks_in_cuts_first_and_last_piece() {
    let table = five_pieces();
    assert_eq!(chunks_in(&table, 3..10), ["ello", ",", " w"]);
    assert_eq!(table.slice(3..10), Ok("ello, w".to_string()));
}

#[test]
fn chunks_in_inside_one_piece() {
    let table = five_pieces();
    assert_eq!(chunks_in(&table, 3..5), ["el"]);
}

#[test]
fn chunks_in_on_piece_boundaries() {
    let table = five_pieces();
    // 2..8 is exactly [hello][,]: no cutting, [ world] not touched.
    assert_eq!(chunks_in(&table, 2..8), ["hello", ","]);
}

#[test]
fn chunks_in_whole_document() {
    let table = five_pieces();
    assert_eq!(chunks_in(&table, 0..table.len()), chunks(&table));
}

#[test]
fn empty_ranges_have_no_chunks() {
    let table = five_pieces();
    assert_eq!(chunks_in(&table, 2..2), Vec::<&str>::new()); // at a boundary
    assert_eq!(chunks_in(&table, 4..4), Vec::<&str>::new()); // inside a piece
    assert_eq!(table.slice(4..4), Ok(String::new()));
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn slice_errors() {
    let table = PieceTable::from_str("é!");
    assert_eq!(
        table.slice(2..1),
        Err(PositionError::ReversedRange { start: 2, end: 1 })
    );
    assert_eq!(
        table.slice(0..4),
        Err(PositionError::OutOfBounds { offset: 4, len: 3 })
    );
    assert_eq!(table.slice(1..3), Err(PositionError::NotCharBoundary(1)));
}

// ---- lines ----

#[test]
fn line_count_basics() {
    let count = |s: &str| PieceTable::from_str(s).line_count();
    assert_eq!(count(""), 1);
    assert_eq!(count("abc"), 1);
    assert_eq!(count("a\n"), 2); // trailing newline: empty last line
    assert_eq!(count("a\nb"), 2);
    assert_eq!(count("\n\n"), 3);
    assert_eq!(count("a\r\nb"), 2); // \r\n is one line break
}

#[test]
fn line_count_follows_edits() {
    let mut table = PieceTable::from_str("one\ntwo");
    table.insert(3, "\nmiddle").unwrap(); // "one\nmiddle\ntwo"
    assert_eq!(table.line_count(), 3);
    table.delete(3..10).unwrap(); // removes "\nmiddle" again
    assert_eq!(table.to_string(), "one\ntwo");
    assert_eq!(table.line_count(), 2);
    table.delete(2..5).unwrap(); // removes "e\nt": joins the lines
    assert_eq!(table.to_string(), "onwo");
    assert_eq!(table.line_count(), 1);
}

#[test]
fn newline_offsets_in_add_buffer() {
    let mut table = PieceTable::from_str("");
    table.insert(0, "a\nb").unwrap();
    table.insert(3, "\n").unwrap();
    // Offsets in the add buffer "a\nb\n", not in the document.
    assert_eq!(table.buffers[1].newlines, [1, 3]);
    assert_eq!(table.line_count(), 3);
}

// ---- offset ↔ point ----

#[test]
fn offset_to_point_in_one_piece() {
    let table = PieceTable::from_str("ab\ncd\n");
    let point = |offset| table.offset_to_point(offset).unwrap();
    assert_eq!(point(0), Point::new(0, 0));
    assert_eq!(point(2), Point::new(0, 2)); // the \n belongs to line 0
    assert_eq!(point(3), Point::new(1, 0));
    assert_eq!(point(5), Point::new(1, 2));
    assert_eq!(point(6), Point::new(2, 0)); // empty last line
}

#[test]
fn offset_to_point_across_pieces() {
    let mut table = PieceTable::from_str("one\ntwo");
    table.insert(3, "\nmid").unwrap(); // [one][\nmid][\ntwo]
    assert_eq!(table.to_string(), "one\nmid\ntwo");
    let point = |offset| table.offset_to_point(offset).unwrap();
    assert_eq!(point(5), Point::new(1, 1)); // newline from the add buffer
    assert_eq!(point(9), Point::new(2, 1)); // newline from the original
    assert_eq!(point(11), Point::new(2, 3));
}

#[test]
fn columns_are_bytes() {
    let table = PieceTable::from_str("é\r\nx");
    assert_eq!(table.offset_to_point(2), Ok(Point::new(0, 2))); // after é
    assert_eq!(table.offset_to_point(3), Ok(Point::new(0, 3))); // after \r
    assert_eq!(table.offset_to_point(4), Ok(Point::new(1, 0)));
    assert_eq!(table.point_to_offset(Point::new(0, 2)), Ok(2));
}

#[test]
fn point_to_offset_valid_columns() {
    let table = PieceTable::from_str("ab\ncd");
    assert_eq!(table.point_to_offset(Point::new(0, 0)), Ok(0));
    assert_eq!(table.point_to_offset(Point::new(0, 2)), Ok(2)); // at the \n
    assert_eq!(table.point_to_offset(Point::new(1, 0)), Ok(3));
    assert_eq!(table.point_to_offset(Point::new(1, 2)), Ok(5)); // document end
}

#[test]
fn point_to_offset_errors() {
    let table = PieceTable::from_str("ab\né");
    assert_eq!(
        table.point_to_offset(Point::new(2, 0)),
        Err(PositionError::LineOutOfBounds { line: 2, line_count: 2 })
    );
    // One past the \n would be on the next line.
    assert_eq!(
        table.point_to_offset(Point::new(0, 3)),
        Err(PositionError::ColumnOutOfBounds { line: 0, byte_col: 3 })
    );
    // Past the end of the document on the last line.
    assert_eq!(
        table.point_to_offset(Point::new(1, 3)),
        Err(PositionError::ColumnOutOfBounds { line: 1, byte_col: 3 })
    );
    // Inside é.
    assert_eq!(
        table.point_to_offset(Point::new(1, 1)),
        Err(PositionError::NotCharBoundary(4))
    );
    // No overflow panic for absurd columns.
    assert_eq!(
        table.point_to_offset(Point::new(1, usize::MAX)),
        Err(PositionError::ColumnOutOfBounds { line: 1, byte_col: usize::MAX })
    );
}

#[test]
fn offset_to_point_errors() {
    let table = PieceTable::from_str("é");
    assert_eq!(
        table.offset_to_point(3),
        Err(PositionError::OutOfBounds { offset: 3, len: 2 })
    );
    assert_eq!(table.offset_to_point(1), Err(PositionError::NotCharBoundary(1)));
}

// ---- char boundaries ----

#[test]
fn next_char_boundary_steps_over_whole_chars() {
    let table = PieceTable::from_str("aé🦀"); // boundaries 0, 1, 3, 7
    let next = |offset| table.next_char_boundary(offset);
    assert_eq!(next(0), Some(1));
    assert_eq!(next(1), Some(3));
    assert_eq!(next(3), Some(7));
    assert_eq!(next(7), None); // document end
    assert_eq!(next(2), Some(3)); // from inside é
    assert_eq!(next(5), Some(7)); // from inside 🦀
    assert_eq!(next(100), None);
}

#[test]
fn prev_char_boundary_steps_over_whole_chars() {
    let table = PieceTable::from_str("aé🦀");
    let prev = |offset| table.prev_char_boundary(offset);
    assert_eq!(prev(7), Some(3));
    assert_eq!(prev(3), Some(1));
    assert_eq!(prev(1), Some(0));
    assert_eq!(prev(0), None); // document start
    assert_eq!(prev(2), Some(1)); // from inside é
    assert_eq!(prev(5), Some(3)); // from inside 🦀
    assert_eq!(prev(100), Some(7));
}

#[test]
fn char_boundaries_across_pieces() {
    let mut table = PieceTable::from_str("é🦀");
    table.insert(2, "x").unwrap(); // [é][x][🦀]
    assert_eq!(table.next_char_boundary(2), Some(3)); // over x
    assert_eq!(table.next_char_boundary(3), Some(7)); // over 🦀
    assert_eq!(table.prev_char_boundary(3), Some(2)); // back over x
    assert_eq!(table.prev_char_boundary(2), Some(0)); // back into the previous piece
}

// ---- clip ----

#[test]
fn is_char_boundary_checks_any_offset() {
    let mut table = PieceTable::from_str("é🦀"); // é 0..2, 🦀 2..6
    table.insert(2, "x").unwrap(); // [é][x][🦀]: é 0..2, x 2..3, 🦀 3..7
    let valid: Vec<usize> = (0..=9).filter(|&o| table.is_char_boundary(o)).collect();
    assert_eq!(valid, [0, 2, 3, 7]);
}

#[test]
fn clip_snaps_inside_a_char() {
    let table = PieceTable::from_str("aé🦀"); // boundaries 0, 1, 3, 7
    assert_eq!(table.clip(2, Bias::Left), 1);
    assert_eq!(table.clip(2, Bias::Right), 3);
    assert_eq!(table.clip(5, Bias::Left), 3);
    assert_eq!(table.clip(5, Bias::Right), 7);
}

#[test]
fn clip_keeps_valid_offsets() {
    let table = PieceTable::from_str("aé🦀");
    for offset in [0, 1, 3, 7] {
        assert_eq!(table.clip(offset, Bias::Left), offset);
        assert_eq!(table.clip(offset, Bias::Right), offset);
    }
}

#[test]
fn clip_past_the_end() {
    let table = PieceTable::from_str("ab");
    assert_eq!(table.clip(99, Bias::Left), 2);
    assert_eq!(PieceTable::new().clip(5, Bias::Right), 0);
}

#[test]
fn clip_point_past_line_end() {
    let table = PieceTable::from_str("ab\ncd\né"); // é is line 2, bytes 6..8
    let clip = |line, col| table.clip_point(Point::new(line, col), Bias::Left);
    assert_eq!(clip(0, 1), Point::new(0, 1)); // valid: unchanged
    assert_eq!(clip(0, 9), Point::new(0, 2)); // before the \n
    assert_eq!(clip(1, 99), Point::new(1, 2));
    assert_eq!(clip(2, 5), Point::new(2, 2)); // last line: document end
    assert_eq!(clip(2, usize::MAX), Point::new(2, 2)); // no overflow
}

#[test]
fn clip_point_inside_a_char() {
    let table = PieceTable::from_str("ab\né");
    assert_eq!(table.clip_point(Point::new(1, 1), Bias::Left), Point::new(1, 0));
    assert_eq!(table.clip_point(Point::new(1, 1), Bias::Right), Point::new(1, 2));
}

#[test]
fn clip_point_below_last_line() {
    let table = PieceTable::from_str("ab\ncd");
    assert_eq!(table.clip_point(Point::new(7, 0), Bias::Left), Point::new(1, 2));

    let table = PieceTable::from_str("a\n"); // line 1 exists, empty
    assert_eq!(table.clip_point(Point::new(1, 5), Bias::Left), Point::new(1, 0));
    assert_eq!(table.clip_point(Point::new(2, 0), Bias::Left), Point::new(1, 0));

    let empty = PieceTable::new();
    assert_eq!(empty.clip_point(Point::new(3, 3), Bias::Right), Point::new(0, 0));
}

// ---- apply ----

use crate::change::Edit;

#[test]
fn apply_multi_cursor_insert() {
    let mut table = PieceTable::from_str("hello world");
    let changes = Changes::from_edits("hello world", [Edit::new(5..5, "!"), Edit::new(11..11, "!")])
        .unwrap();
    table.apply(&changes).unwrap();
    assert_eq!(chunks(&table), ["hello", "!", " world", "!"]);
}

#[test]
fn apply_replace_and_delete() {
    let doc = "foo bar baz";
    let mut table = PieceTable::from_str(doc);
    let changes = Changes::from_edits(doc, [Edit::new(4..7, "qux"), Edit::new(8..11, "")]).unwrap();
    table.apply(&changes).unwrap();
    assert_eq!(table.to_string(), "foo qux ");
}

#[test]
fn apply_length_mismatch_changes_nothing() {
    let mut table = PieceTable::from_str("abc");
    let changes = Changes::from_edits("ab", [Edit::new(0..0, "x")]).unwrap();
    assert_eq!(
        table.apply(&changes),
        Err(ApplyError::LengthMismatch { expected: 2, actual: 3 })
    );
    assert_eq!(chunks(&table), ["abc"]);
}

#[test]
fn apply_bad_boundary_changes_nothing() {
    // Made for "ab!" (3 bytes), applied to "é!" (also 3 bytes): the
    // insert at 0 would be fine, but the delete ends inside é.
    let mut table = PieceTable::from_str("é!");
    let changes = Changes::from_edits("ab!", [Edit::new(0..0, "x"), Edit::new(0..1, "")]).unwrap();
    assert_eq!(table.apply(&changes), Err(ApplyError::NotCharBoundary(1)));
    assert_eq!(chunks(&table), ["é!"]);
}

// ---- TextSource ----

#[test]
fn changes_can_be_built_from_the_table() {
    let table = five_pieces(); // "> hello, world!"
    let doc = table.to_string();
    let edits = || [Edit::new(3..10, "X"), Edit::new(14..15, "?")];
    let changes = Changes::from_edits(&table, edits()).unwrap();
    assert_eq!(changes, Changes::from_edits(doc.as_str(), edits()).unwrap());
    assert_eq!(changes.invert(&table), changes.invert(doc.as_str()));
    assert_eq!(
        Changes::from_edits(&table, [Edit::new(0..99, "")]),
        Err(crate::change::EditError::OutOfBounds { end: 99, len: 15 })
    );
}

// ---- multi-cursor fragmentation ----

use crate::change::Assoc;

/// Simulate `cursors` cursors typing "a" `keystrokes` times, the way
/// an editor would: one `Changes` per keystroke, then move every
/// cursor past its own "a" with `map_pos`.
///
/// The document is "line\n" per cursor, each cursor before a `\n`.
fn type_with_cursors(cursors: usize, keystrokes: usize) -> PieceTable {
    let mut table = PieceTable::from_str(&"line\n".repeat(cursors));
    let mut positions: Vec<usize> = (0..cursors).map(|i| i * 5 + 4).collect();

    for _ in 0..keystrokes {
        keystroke(&mut table, &mut positions);
    }

    let typed = "a".repeat(keystrokes);
    assert_eq!(table.to_string(), format!("line{typed}\n").repeat(cursors));
    table.check_invariants();
    table
}

/// One keystroke: type "a" at every cursor, then move the cursors.
fn keystroke(table: &mut PieceTable, positions: &mut [usize]) {
    let edits = positions.iter().map(|&p| Edit::new(p..p, "a"));
    // Built from the document itself (`TextSource`): no rendering per
    // keystroke, just two char-boundary lookups per cursor.
    let changes = Changes::from_edits(&*table, edits).unwrap();
    table.apply(&changes).unwrap();
    for p in positions.iter_mut() {
        *p = changes.map_pos(*p, Assoc::After).unwrap();
    }
}

#[test]
fn one_cursor_typing_stays_compact() {
    // [line] [aaaa…] [\n]: the typing optimization extends one piece.
    for keystrokes in [1, 10, 100] {
        assert_eq!(type_with_cursors(1, keystrokes).pieces.len(), 3);
    }
}

#[test]
fn multi_cursor_typing_stays_compact() {
    // The first keystroke splits the original piece around every
    // cursor: 2N + 1 pieces. With lanes, every later keystroke
    // extends each cursor's piece in its own buffer:
    //
    //   lane 0: a₁ b₁ c₁ …    lane 1: a₂ b₂ c₂ …    lane 2: a₃ b₃ c₃ …
    //
    // (With one shared add buffer it was N·(K + 1) + 1.)
    let n = 3;
    for k in [1, 4, 50] {
        let table = type_with_cursors(n, k);
        assert_eq!(table.pieces.len(), 2 * n + 1, "{k} keystrokes");
        assert_eq!(table.buffers.len(), 1 + n); // original + one per lane
    }
}

#[test]
fn removing_a_cursor_costs_one_keystroke_of_pieces() {
    let mut table = PieceTable::from_str(&"line\n".repeat(3));
    let mut positions = vec![4, 9, 14];
    keystroke(&mut table, &mut positions);
    keystroke(&mut table, &mut positions);
    assert_eq!(table.pieces.len(), 7);

    // Drop the first cursor: the others shift down one lane, into
    // buffers whose tails belong to someone else, so each of them
    // gets a new piece once...
    positions.remove(0);
    keystroke(&mut table, &mut positions);
    assert_eq!(table.pieces.len(), 9);

    // ...and from then on they extend those new pieces again.
    keystroke(&mut table, &mut positions);
    keystroke(&mut table, &mut positions);
    assert_eq!(table.pieces.len(), 9);
    assert_eq!(table.to_string(), "lineaa\nlineaaaaa\nlineaaaaa\n");
}

/// Prints piece counts for bigger numbers. Not a check, a measurement:
/// `cargo test fragmentation_table -- --ignored --nocapture`
#[test]
#[ignore]
fn fragmentation_table() {
    println!("{:>8} {:>11} {:>8}", "cursors", "keystrokes", "pieces");
    for cursors in [1, 10, 100] {
        for keystrokes in [10, 100] {
            let pieces = type_with_cursors(cursors, keystrokes).pieces.len();
            println!("{cursors:>8} {keystrokes:>11} {pieces:>8}");
        }
    }
}

mod props {
    use super::*;
    use crate::testing::{char_boundaries, make_edits, raw_edits, text};
    use proptest::prelude::*;
    use proptest::sample::Index;

    /// The seed of one edit: insert (`true`) or delete, two positions,
    /// and the text to insert.
    type RawOp = (bool, Index, Index, String);

    fn raw_ops() -> impl Strategy<Value = Vec<RawOp>> {
        prop::collection::vec((any::<bool>(), any::<Index>(), any::<Index>(), text(5)), 0..30)
    }

    /// Apply one op to both the model and the table: an insert at `a`,
    /// or a delete of the range between `a` and `b`.
    fn apply_op(model: &mut String, table: &mut PieceTable, (is_insert, a, b, text): RawOp) {
        let boundaries = char_boundaries(model);
        let a = *a.get(&boundaries);
        let b = *b.get(&boundaries);
        if is_insert {
            model.insert_str(a, &text);
            table.insert(a, &text).unwrap();
        } else {
            let range = a.min(b)..a.max(b);
            model.replace_range(range.clone(), "");
            table.delete(range).unwrap();
        }
    }

    /// A table cut into many pieces by random inserts and deletes, and
    /// the `String` it should be equal to.
    fn edited_table() -> impl Strategy<Value = (PieceTable, String)> {
        (text(20), raw_ops()).prop_map(|(initial, ops)| {
            let mut model = initial.clone();
            let mut table = PieceTable::from_str(&initial);
            for op in ops {
                apply_op(&mut model, &mut table, op);
            }
            (table, model)
        })
    }

    proptest! {
        #[test]
        fn from_str_round_trips(text in any::<String>()) {
            let table = PieceTable::from_str(&text);
            table.check_invariants();
            prop_assert_eq!(table.len(), text.len());
            prop_assert_eq!(table.to_string(), text);
        }

        /// Checked after *every* op, not only at the end, so a failure
        /// points at the op that broke the table.
        #[test]
        fn edits_match_string(initial in text(20), ops in raw_ops()) {
            let mut model = initial.clone();
            let mut table = PieceTable::from_str(&initial);
            for op in ops {
                apply_op(&mut model, &mut table, op);
                table.check_invariants();
                prop_assert_eq!(table.len(), model.len());
                prop_assert_eq!(table.to_string(), model.clone());
                prop_assert_eq!(table.line_count(), model.matches('\n').count() + 1);
            }
        }

        #[test]
        fn apply_matches_changes_apply(
            (mut table, _) in edited_table(),
            raw_changes in prop::collection::vec(raw_edits(), 1..4),
        ) {
            // Several changes in a row, each made for the current text.
            for raw in raw_changes {
                let doc = table.to_string();
                let changes = Changes::from_edits(&doc, make_edits(&doc, raw)).unwrap();
                let expected = changes.apply(&doc).unwrap();

                table.apply(&changes).unwrap();
                table.check_invariants();
                prop_assert_eq!(table.to_string(), expected);
            }
        }

        #[test]
        fn slices_match_string((table, model) in edited_table(), ends in any::<(Index, Index)>()) {
            let boundaries = char_boundaries(&model);
            let (a, b) = (*ends.0.get(&boundaries), *ends.1.get(&boundaries));
            let range = a.min(b)..a.max(b);

            let chunks: Vec<&str> = table.chunks_in(range.clone()).unwrap().collect();
            prop_assert!(chunks.iter().all(|c| !c.is_empty()), "empty chunk: {chunks:?}");
            prop_assert_eq!(chunks.concat(), &model[range]);
        }

        #[test]
        fn offset_point_round_trip((table, model) in edited_table(), index in any::<Index>()) {
            let offset = *index.get(&char_boundaries(&model));
            // The model, computed straight from the String.
            let before = &model[..offset];
            let expected = Point::new(
                before.matches('\n').count(),
                offset - before.rfind('\n').map_or(0, |i| i + 1),
            );
            prop_assert_eq!(table.offset_to_point(offset), Ok(expected));
            prop_assert_eq!(table.point_to_offset(expected), Ok(offset));
        }

        /// Walking char by char visits exactly the char boundaries,
        /// forwards and backwards.
        #[test]
        fn char_walk_visits_every_boundary((table, model) in edited_table()) {
            let boundaries = char_boundaries(&model);

            let forward: Vec<usize> =
                std::iter::successors(Some(0), |&o| table.next_char_boundary(o)).collect();
            prop_assert_eq!(&forward, &boundaries);

            let mut backward: Vec<usize> =
                std::iter::successors(Some(table.len()), |&o| table.prev_char_boundary(o))
                    .collect();
            backward.reverse();
            prop_assert_eq!(&backward, &boundaries);
        }

        #[test]
        fn clip_snaps_to_the_nearest_boundary(
            (table, model) in edited_table(),
            index in any::<Index>(),
        ) {
            // Any byte offset, valid or not, up to 2 past the end.
            let offset = index.index(model.len() + 3);
            prop_assert_eq!(table.is_char_boundary(offset), model.is_char_boundary(offset));

            let left = table.clip(offset, Bias::Left);
            let right = table.clip(offset, Bias::Right);
            let clamped = offset.min(model.len());
            // Valid, and the closest boundary on its side.
            prop_assert!(model.is_char_boundary(left) && model.is_char_boundary(right));
            prop_assert!(left <= clamped && clamped <= right);
            prop_assert!((left + 1..clamped).all(|i| !model.is_char_boundary(i)));
            prop_assert!((clamped + 1..right).all(|i| !model.is_char_boundary(i)));
        }

        #[test]
        fn clip_point_gives_valid_points(
            (table, _) in edited_table(),
            raw in any::<(Index, Index)>(),
        ) {
            // Any point, valid or not: up to 2 lines below the last one,
            // columns up to 40 bytes.
            let line_count = table.line_count();
            let point = Point::new(raw.0.index(line_count + 2), raw.1.index(41));
            for bias in [Bias::Left, Bias::Right] {
                let clipped = table.clip_point(point, bias);
                prop_assert!(table.point_to_offset(clipped).is_ok(), "{clipped:?} invalid");
                if point.line < line_count {
                    prop_assert_eq!(clipped.line, point.line);
                }
                if table.point_to_offset(point).is_ok() {
                    prop_assert_eq!(clipped, point);
                }
            }
        }
    }
}
