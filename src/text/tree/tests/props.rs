//! Property tests: the tree against a `String`, after random edits.

use std::borrow::Cow;

use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::testing::{char_boundaries, make_edits, raw_edits, text};

#[derive(Debug, Clone, Copy)]
enum Read {
    Next,
    Prev,
    Peek,
    PeekBack,
}

fn read() -> impl Strategy<Value = Read> {
    prop_oneof![Just(Read::Next), Just(Read::Prev), Just(Read::Peek), Just(Read::PeekBack)]
}

/// Follow `reads` from `start` (an `Index` into the char boundaries)
/// and check every one against `text` itself.
fn check_scanner(tree: &PieceTree, text: &str, start: Index, reads: &[Read]) -> Result<(), TestCaseError> {
    let boundaries = char_boundaries(text);
    let mut offset = boundaries[start.index(boundaries.len())];
    let mut scanner = tree.scanner(offset).unwrap();
    for &read in reads {
        let ahead = text[offset..].chars().next();
        let behind = text[..offset].chars().next_back();
        let got = match read {
            Read::Next => scanner.next(),
            Read::Prev => scanner.prev(),
            Read::Peek => scanner.peek(),
            Read::PeekBack => scanner.peek_back(),
        };
        let (want, moved) = match read {
            Read::Next => (ahead, ahead.map_or(0, |c| c.len_utf8() as isize)),
            Read::Prev => (behind, behind.map_or(0, |c| -(c.len_utf8() as isize))),
            Read::Peek => (ahead, 0),
            Read::PeekBack => (behind, 0),
        };
        prop_assert_eq!(got, want, "{:?} at {}", read, offset);
        offset = offset.checked_add_signed(moved).unwrap();
        prop_assert_eq!(scanner.offset(), offset);
    }
    Ok(())
}

proptest! {
    /// Random reads both ways agree with the `String`: in edited
    /// trees ...
    #[test]
    fn a_scanner_agrees_with_the_string(
        (tree, model) in edited_tree(),
        start in any::<Index>(),
        reads in prop::collection::vec(read(), 0..80),
    ) {
        check_scanner(&tree, &model, start, &reads)?;
    }

    /// ... and in deep ones, multi-byte chars cut one per piece.
    #[test]
    fn a_scanner_agrees_with_the_string_in_a_deep_tree(
        text in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n')], 1..60)
            .prop_map(String::from_iter),
        start in any::<Index>(),
        reads in prop::collection::vec(read(), 0..200),
    ) {
        let cuts: Vec<usize> = char_boundaries(&text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
        let tree = tree_with_cuts(&text, &cuts);
        check_scanner(&tree, &text, start, &reads)?;
    }
}

/// Follow `moves` (true: next piece, false: previous) from `offset`,
/// checking every step against the list of pieces.
fn check_walk(tree: &PieceTree, offset: usize, moves: &[bool]) -> Result<(), TestCaseError> {
    let pieces = starts_and_pieces(tree);
    let (mut walk, inner) = tree.walk(offset);
    if pieces.is_empty() {
        prop_assert_eq!(walk.piece(), None);
        return Ok(());
    }
    // The piece starting at or before `offset`: at a boundary the one
    // starting there, at the end the last.
    let mut at = pieces.iter().rposition(|&(start, _)| start <= offset).unwrap();
    prop_assert_eq!(inner, offset - pieces[at].0);
    prop_assert_eq!(walk_at(tree, &walk), Some(pieces[at]));
    for &forward in moves {
        let moved = if forward { walk.next_piece() } else { walk.prev_piece() };
        let can = if forward { at + 1 < pieces.len() } else { at > 0 };
        prop_assert_eq!(moved.is_some(), can);
        if can {
            at = if forward { at + 1 } else { at - 1 };
        }
        prop_assert_eq!(walk_at(tree, &walk), Some(pieces[at]));
    }
    Ok(())
}

proptest! {
    /// Random steps both ways visit the tree's pieces in order, with
    /// their offsets, and stay put at either end: in edited trees ...
    #[test]
    fn a_walk_agrees_with_the_pieces(
        (tree, model) in edited_tree(),
        at in any::<prop::sample::Index>(),
        moves in prop::collection::vec(any::<bool>(), 0..60),
    ) {
        check_walk(&tree, at.index(model.len() + 1), &moves)?;
    }

    /// ... and in deep ones, one piece per char.
    #[test]
    fn a_walk_agrees_with_the_pieces_of_a_deep_tree(
        len in 1..120usize,
        at in any::<prop::sample::Index>(),
        moves in prop::collection::vec(any::<bool>(), 0..200),
    ) {
        let (_, tree) = one_piece_per_char(len);
        check_walk(&tree, at.index(len + 1), &moves)?;
    }
}
/// The seed of one edit. Positions are `Index` seeds that become char
/// boundaries once the text is known; `None` means "at the cursor",
/// where the previous edit ended. That makes typing runs (which
/// extend a piece) and backspacing common instead of almost never.
#[derive(Debug, Clone)]
enum RawTreeEdit {
    Insert(Option<Index>, String),
    /// Delete the range between two random positions.
    Delete(Index, Index),
    /// Delete the char before the cursor, if there is one.
    Backspace,
}

/// Mostly inserts, so trees still grow to depth 3–4 with
/// `MAX_ENTRIES` 4, but with enough deletes to shrink them again.
fn raw_tree_edits() -> impl Strategy<Value = Vec<RawTreeEdit>> {
    let edit = prop_oneof![
        6 => (prop::option::of(any::<Index>()), text(4))
            .prop_map(|(at, text)| RawTreeEdit::Insert(at, text)),
        1 => (any::<Index>(), any::<Index>()).prop_map(|(a, b)| RawTreeEdit::Delete(a, b)),
        2 => Just(RawTreeEdit::Backspace),
    ];
    prop::collection::vec(edit, 0..100)
}

/// The same edit on the model and the tree. Returns the new cursor.
fn apply_edit(
    model: &mut String,
    tree: &mut PieceTree,
    cursor: usize,
    edit: RawTreeEdit,
) -> usize {
    let range = match edit {
        RawTreeEdit::Insert(at, text) => {
            let offset = match at {
                Some(index) => *index.get(&char_boundaries(model)),
                None => cursor,
            };
            model.insert_str(offset, &text);
            tree.insert(offset, &text).unwrap();
            return offset + text.len();
        }
        RawTreeEdit::Delete(a, b) => {
            let boundaries = char_boundaries(model);
            let (a, b) = (*a.get(&boundaries), *b.get(&boundaries));
            a.min(b)..a.max(b)
        }
        RawTreeEdit::Backspace => match model[..cursor].chars().next_back() {
            Some(c) => cursor - c.len_utf8()..cursor,
            None => cursor..cursor,
        },
    };
    model.replace_range(range.clone(), "");
    tree.delete(range.clone()).unwrap();
    // The cursor stays at the same text: before the range, it doesn't
    // move; inside, it goes to the start; after, it moves left.
    if cursor <= range.start {
        cursor
    } else {
        range.start + cursor.saturating_sub(range.end)
    }
}

/// A tree shaped by random edits, and the `String` it should equal.
fn edited_tree() -> impl Strategy<Value = (PieceTree, String)> {
    (text(20), raw_tree_edits()).prop_map(|(initial, edits)| {
        let mut model = initial.clone();
        let mut tree = PieceTree::from_str(&initial);
        let mut cursor = 0;
        for edit in edits {
            cursor = apply_edit(&mut model, &mut tree, cursor, edit);
        }
        (tree, model)
    })
}

proptest! {
    /// `line_of`, `line_start`, `line_range` and `line` agree with the
    /// `String`, in a deep tree (one piece per byte) of a text with many
    /// lines, some of them ending in `\r\n`.
    #[test]
    fn line_of_and_line_range_agree_with_the_string(
        text in prop::collection::vec(prop_oneof![Just('\n'), Just('a'), Just('é'), Just('\r')], 0..40)
            .prop_map(String::from_iter)
    ) {
        let cuts: Vec<usize> = char_boundaries(&text).into_iter().filter(|&i| i > 0 && i < text.len()).collect();
        // `tree_with_cuts` needs a piece; an empty text has none.
        let tree = if text.is_empty() { PieceTree::new() } else { tree_with_cuts(&text, &cuts) };
        for offset in 0..=text.len() + 1 {
            let expected = (offset <= text.len()).then(|| text.as_bytes()[..offset].iter().filter(|&&b| b == b'\n').count());
            prop_assert_eq!(tree.line_of(offset), expected, "offset {}", offset);
        }
        let mut start = 0;
        let last = tree.line_count() - 1;
        for (line, content) in text.split('\n').enumerate() {
            prop_assert_eq!(tree.line_range(line), Some(start..start + content.len()));
            // The `\r` of a `\r\n` goes; the last line has no `\n` after it.
            let shown = if line < last { content.strip_suffix('\r').unwrap_or(content) } else { content };
            let got = tree.line(line);
            prop_assert_eq!(got.as_deref(), Some(shown), "line {}", line);
            prop_assert_eq!(tree.line_start(line), Some(start));
            start += content.len() + 1;
        }
        prop_assert_eq!(tree.line_range(tree.line_count()), None);
        prop_assert_eq!(tree.line(tree.line_count()), None);
        prop_assert_eq!(tree.line_start(tree.line_count()), None);
    }

    #[test]
    fn from_str_round_trips(text in any::<String>()) {
        let tree = PieceTree::from_str(&text);
        tree.check_invariants();
        prop_assert_eq!(tree.len(), text.len());
        prop_assert_eq!(tree.to_string(), text);
    }

    /// Edits keep the tree equal to the `String`, its invariants and
    /// its line count. Checked after *every* edit, so a failure
    /// points at the edit that broke it.
    #[test]
    fn edits_match_the_string(initial in text(20), edits in raw_tree_edits()) {
        let mut model = initial.clone();
        let mut tree = PieceTree::from_str(&initial);
        let mut cursor = 0;
        for edit in edits {
            cursor = apply_edit(&mut model, &mut tree, cursor, edit);

            tree.check_invariants();
            prop_assert_eq!(tree.len(), model.len());
            prop_assert_eq!(tree.line_count(), model.matches('\n').count() + 1);
            prop_assert_eq!(tree.to_string(), model.clone());
            prop_assert!(tree.chunks().all(|c| !c.is_empty()));
        }
    }

    #[test]
    fn compact_keeps_the_document((mut tree, mut model) in edited_tree(), edits in raw_tree_edits()) {
        tree.compact();
        tree.check_invariants();
        prop_assert_eq!(tree.to_string(), model.clone());
        prop_assert_eq!(tree.line_count(), model.matches('\n').count() + 1);
        prop_assert!(tree.chunks().count() <= 1);

        // And it edits like any tree afterwards.
        let mut cursor = 0;
        for edit in edits {
            cursor = apply_edit(&mut model, &mut tree, cursor, edit);
            tree.check_invariants();
            prop_assert_eq!(tree.to_string(), model.clone());
        }
    }

    #[test]
    fn first_non_boundary_agrees_with_is_char_boundary(
        (tree, model) in edited_tree(),
        picks in prop::collection::vec(any::<Index>(), 0..20),
    ) {
        // All offsets: the first one inside a char, if any.
        let expected = (0..=model.len()).find(|&o| !model.is_char_boundary(o));
        prop_assert_eq!(tree.first_non_boundary(0..=model.len()), expected);
        // A sparse ascending selection: leaves get skipped in between.
        let mut offsets: Vec<usize> = picks.iter().map(|i| i.index(model.len() + 1)).collect();
        offsets.sort_unstable();
        let expected = offsets.iter().copied().find(|&o| !model.is_char_boundary(o));
        prop_assert_eq!(tree.first_non_boundary(offsets), expected);
    }

    /// Every char boundary maps to the point the `String` says, and
    /// back. Trees shaped by inserts and deletes have newlines spread
    /// over many leaves, and leaves without any.
    #[test]
    fn offset_point_round_trip((tree, model) in edited_tree()) {
        for offset in char_boundaries(&model) {
            let before = &model[..offset];
            let expected = Point::new(
                before.matches('\n').count(),
                offset - before.rfind('\n').map_or(0, |i| i + 1),
            );
            prop_assert_eq!(tree.offset_to_point(offset), Ok(expected));
            prop_assert_eq!(tree.point_to_offset(expected), Ok(offset));
        }
    }

    /// Walking char by char visits exactly the char boundaries,
    /// forwards and backwards.
    #[test]
    fn char_walk_visits_every_boundary((tree, model) in edited_tree()) {
        let boundaries = char_boundaries(&model);

        let forward: Vec<usize> =
            std::iter::successors(Some(0), |&o| tree.next_char_boundary(o)).collect();
        prop_assert_eq!(&forward, &boundaries);

        let mut backward: Vec<usize> =
            std::iter::successors(Some(tree.len()), |&o| tree.prev_char_boundary(o))
                .collect();
        backward.reverse();
        prop_assert_eq!(&backward, &boundaries);
    }

    #[test]
    fn clip_snaps_to_the_nearest_boundary(
        (tree, model) in edited_tree(),
        index in any::<Index>(),
    ) {
        // Any byte offset, valid or not, up to 2 past the end.
        let offset = index.index(model.len() + 3);
        prop_assert_eq!(tree.is_char_boundary(offset), model.is_char_boundary(offset));

        let left = tree.clip(offset, Bias::Left);
        let right = tree.clip(offset, Bias::Right);
        let clamped = offset.min(model.len());
        // Valid, and the closest boundary on its side.
        prop_assert!(model.is_char_boundary(left) && model.is_char_boundary(right));
        prop_assert!(left <= clamped && clamped <= right);
        prop_assert!((left + 1..clamped).all(|i| !model.is_char_boundary(i)));
        prop_assert!((clamped + 1..right).all(|i| !model.is_char_boundary(i)));
    }

    #[test]
    fn clip_point_gives_valid_points(
        (tree, _) in edited_tree(),
        raw in any::<(Index, Index)>(),
    ) {
        // Any point, valid or not: up to 2 lines below the last one,
        // columns up to 40 bytes.
        let line_count = tree.line_count();
        let point = Point::new(raw.0.index(line_count + 2), raw.1.index(41));
        for bias in [Bias::Left, Bias::Right] {
            let clipped = tree.clip_point(point, bias);
            prop_assert!(tree.point_to_offset(clipped).is_ok(), "{clipped:?} invalid");
            if point.line < line_count {
                prop_assert_eq!(clipped.line, point.line);
            }
            if tree.point_to_offset(point).is_ok() {
                prop_assert_eq!(clipped, point);
            }
        }
    }

    #[test]
    fn slices_match_string((tree, model) in edited_tree(), ends in any::<(Index, Index)>()) {
        let boundaries = char_boundaries(&model);
        let (a, b) = (*ends.0.get(&boundaries), *ends.1.get(&boundaries));
        let range = a.min(b)..a.max(b);

        let chunks: Vec<&str> = tree.chunks_in(range.clone()).unwrap().collect();
        prop_assert!(chunks.iter().all(|c| !c.is_empty()), "empty chunk: {chunks:?}");
        prop_assert_eq!(chunks.concat(), &model[range.clone()]);
        // One read: borrowed exactly when there is no second chunk to join.
        let text = tree.text_in(range.clone()).unwrap();
        prop_assert_eq!(matches!(text, Cow::Borrowed(_)), chunks.len() <= 1);
        prop_assert_eq!(&*text, &model[range]);
    }

    /// `apply` gives the text `Patch::apply` gives. Several changes in
    /// a row, each made for the current text, so lanes are reused
    /// across changes.
    #[test]
    fn apply_matches_patch_apply(
        (mut tree, _) in edited_tree(),
        raw_patches in prop::collection::vec(raw_edits(), 1..4),
    ) {
        for raw in raw_patches {
            let doc = tree.to_string();
            let patch = Patch::from_edits(&doc, make_edits(&doc, raw)).unwrap();
            let expected = patch.apply(&doc).unwrap();

            tree.apply(&patch).unwrap();
            tree.check_invariants();
            prop_assert_eq!(tree.to_string(), expected);
            prop_assert!(tree.chunks().all(|c| !c.is_empty()));
        }
    }

    /// Building a `Patch` from the tree (`TextSource`) gives exactly
    /// what building it from the rendered text gives: the same ops,
    /// the same inverse, and the same error for bad edits.
    #[test]
    fn patches_from_the_tree_match_patches_from_its_text(
        (tree, model) in edited_tree(),
        raw in prop::collection::vec((any::<Index>(), any::<Index>(), text(3)), 0..5),
    ) {
        // Any byte offsets up to 2 past the end, not only char
        // boundaries, so some edits are invalid. Sorted and paired up,
        // so they are ordered and don't overlap.
        let mut points: Vec<usize> = raw
            .iter()
            .flat_map(|(a, b, _)| [a.index(model.len() + 3), b.index(model.len() + 3)])
            .collect();
        points.sort();
        let edits: Vec<Edit<'static>> = points
            .chunks(2)
            .zip(&raw)
            .map(|(ends, (_, _, text))| Edit::new(ends[0]..ends[1], text.clone()))
            .collect();

        let from_tree = Patch::from_edits(&tree, edits.clone());
        let from_text = Patch::from_edits(model.as_str(), edits);
        prop_assert_eq!(&from_tree, &from_text);
        if let Ok(patch) = from_text {
            prop_assert_eq!(patch.invert(&tree), patch.invert(model.as_str()));
        }
    }

    /// `locate` finds, for every byte offset, the piece the walk over
    /// all pieces says contains it, and the right offset inside it.
    #[test]
    fn locate_agrees_with_pieces((tree, _) in edited_tree()) {
        let mut piece_start = 0;
        for piece in tree.pieces() {
            for inner in 0..piece.len {
                let found = tree.locate(piece_start + inner).unwrap();
                prop_assert_eq!(found, (*piece, inner));
            }
            piece_start += piece.len;
        }
        prop_assert_eq!(tree.locate(tree.len()), None);
    }
}
