//! Columns in other units: a [`Position`] to and from an offset, by
//! scanning one line.

use std::ops::Range;

use super::PieceTree;
use crate::text::position::{Position, PositionError, Unit};

/// Where a column falls in a line's text.
enum Column {
    /// On a char boundary: this offset.
    At(usize),
    /// Inside the char starting at this offset.
    Inside(usize),
    /// Past the end of the text scanned.
    Past,
}

impl PieceTree {
    /// The line and column of `offset`, the column counted in `unit`:
    /// for a language server (`Unit::Utf16` by default) or tree-sitter
    /// (`Unit::Bytes`).
    ///
    /// ```text
    /// "aé🦀b":  offset 7 (before b) → column 7 in bytes, 4 in UTF-16, 3 in chars
    /// ```
    ///
    /// O(log n) to find the line, then a scan of the line up to `offset`
    /// (none for bytes).
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset.
    pub fn position(&self, offset: usize, unit: Unit) -> Result<Position, PositionError> {
        let point = self.offset_to_point(offset)?;
        let column = match unit {
            Unit::Bytes => point.byte_col,
            _ => {
                let start = offset - point.byte_col;
                let chunks = self.chunks_in(start..offset).expect("a line\x27s start and an offset in it");
                chunks.map(|chunk| unit.measure(chunk)).sum()
            }
        };
        Ok(Position::new(point.line, column))
    }

    /// The offset of `position`, its column counted in `unit`: exact, or
    /// an error. Columns go from 0 to the end of the line, the `\r` of a
    /// `\r\n` included.
    ///
    /// O(log n) to find the line, then a scan of it up to the column.
    ///
    /// # Errors
    ///
    /// - `LineOutOfBounds` if there is no such line,
    /// - `ColumnPastLineEnd` if the column is past the end of the line,
    /// - `ColumnInsideChar` if it falls inside a char (half a surrogate
    ///   pair in UTF-16).
    pub fn offset_of(&self, position: Position, unit: Unit) -> Result<usize, PositionError> {
        let Position { line, column } = position;
        let range = self.line_range(line).ok_or(PositionError::LineOutOfBounds { line, line_count: self.line_count() })?;
        match self.find_column(range, column, unit) {
            Column::At(offset) => Ok(offset),
            Column::Inside(_) => Err(PositionError::ColumnInsideChar { line, column }),
            Column::Past => Err(PositionError::ColumnPastLineEnd { line, column }),
        }
    }

    /// The offset of `position`, snapped instead of failing, as LSP says
    /// for positions a server sends:
    ///
    /// - past the last line → the end of the text,
    /// - at or past the end of its line → the line end, before the `\r`
    ///   of a `\r\n` (which LSP doesn't count),
    /// - inside a char → its start,
    /// - otherwise exact, as [`offset_of`](Self::offset_of).
    pub fn offset_near(&self, position: Position, unit: Unit) -> usize {
        let Some(mut range) = self.line_range(position.line) else {
            return self.len();
        };
        let broken = position.line + 1 < self.line_count();
        if broken && range.start < range.end && self.text_in(range.end - 1..range.end).as_deref() == Ok("\r") {
            range.end -= 1;
        }
        let end = range.end;
        match self.find_column(range, position.column, unit) {
            Column::At(offset) | Column::Inside(offset) => offset,
            Column::Past => end,
        }
    }

    /// Where `column`, counted in `unit`, falls in the text of `range`
    /// (one line), scanning it from the start.
    fn find_column(&self, range: Range<usize>, column: usize, unit: Unit) -> Column {
        let mut offset = range.start;
        let mut left = column; // units still to pass
        for chunk in self.chunks_in(range).expect("a line range is a valid range") {
            // ASCII is one of every unit: a run of it goes in one step.
            let mut rest = chunk;
            while !rest.is_empty() {
                let ascii = rest.bytes().take_while(u8::is_ascii).count();
                if left <= ascii {
                    return Column::At(offset + left);
                }
                left -= ascii;
                offset += ascii;
                rest = &rest[ascii..];
                let Some(c) = rest.chars().next() else { break };
                // Here `left > 0`: the check above returned at 0.
                let width = unit.width(c);
                if left < width {
                    return Column::Inside(offset);
                }
                left -= width;
                offset += c.len_utf8();
                rest = &rest[c.len_utf8()..];
            }
        }
        if left == 0 { Column::At(offset) } else { Column::Past }
    }
}
