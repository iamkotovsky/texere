//! Reading the piece tree char by char in both directions: `Scanner`,
//! on top of `Walk`, which steps from piece to piece.
//!
//! `Walk` keeps no path: only the root, the current leaf and the piece in
//! it. Inside a leaf it steps along the slice; at a leaf's edge it seeks
//! again from the root, at the offset where the leaf ends (or starts).
//! A path would make that step O(1) amortized instead of O(log n), but
//! it has to be stored inline (to avoid allocating), and a value that
//! big is copied whole every time it moves: 780 bytes per scanner made
//! a motion 4.8× slower than the hand-written arrow keys (see "Command
//! budget" in docs/benchmarks.md). A walk is 48 bytes.
//!
//! ```text
//!                  root  [ A | B | C ]
//!                              │            at the end of B2: seek from the
//!              B  [ B0 | B1 | B2 | B3 ]     root at B2's end offset, Bias::Right
//!                              │            → the first piece of B3
//!     B2 (leaf)  [ p0 | p1 | p2 | p3 ]      leaf = B2's pieces, index = 3
//! ```

use std::fmt;

use super::node::{find_entry, Node};
use super::PieceTree;
use crate::text::piece::Piece;
use crate::text::position::{Bias, PositionError};

/// A position at one piece of the tree, which can step to the piece
/// before or after it.
///
/// Stepping inside a leaf is O(1). Crossing to another leaf seeks again
/// from the root, O(log n), once per leaf (8 to 16 pieces in release
/// builds), through nodes the previous seek has just read, so usually
/// in cache.
#[derive(Clone, Copy)]
pub(super) struct Walk<'a> {
    root: &'a Node,
    /// The document's length: where stepping forward ends.
    len: usize,
    /// The pieces of the current leaf.
    leaf: &'a [Piece],
    /// The current piece in `leaf`. `leaf` is empty only in an empty
    /// document, which has no pieces at all.
    index: usize,
    /// The document offset where the current piece starts.
    start: usize,
}

impl PieceTree {
    /// A walk at the piece that holds `offset`, and `offset`'s position
    /// inside that piece. At a boundary between pieces that is the piece
    /// starting there (as `locate`); at the end of the document, the last
    /// piece, with the position at its end. `offset <= self.len()`.
    #[inline(always)]
    pub(super) fn walk(&self, offset: usize) -> (Walk<'_>, usize) {
        debug_assert!(offset <= self.len(), "walk: offset {offset} past the end");
        let mut walk = Walk { root: &self.root, len: self.len(), leaf: &[], index: 0, start: 0 };
        // At the end no piece starts at `offset`: lean left, onto the
        // end of the last piece.
        let bias = if offset < self.len() { Bias::Right } else { Bias::Left };
        let inner = walk.seek(offset, bias);
        (walk, inner)
    }
}

impl<'a> Walk<'a> {
    /// The current piece; `None` only in an empty document.
    #[inline]
    pub(super) fn piece(&self) -> Option<&'a Piece> {
        self.leaf.get(self.index)
    }

    /// The document offset where the current piece starts.
    #[inline]
    pub(super) fn start(&self) -> usize {
        self.start
    }

    /// Step to the next piece and return it, or return `None` (and stay)
    /// at the last one.
    pub(super) fn next_piece(&mut self) -> Option<&'a Piece> {
        let old = self.piece()?;
        let end = self.start + old.len;
        if self.index + 1 < self.leaf.len() {
            self.index += 1;
            self.start = end;
        } else if end < self.len {
            // The first piece of the next leaf: the one starting at `end`.
            self.seek(end, Bias::Right);
        } else {
            return None;
        }
        self.piece()
    }

    /// Step to the previous piece and return it, or return `None` (and
    /// stay) at the first one.
    pub(super) fn prev_piece(&mut self) -> Option<&'a Piece> {
        self.piece()?;
        if self.index > 0 {
            self.index -= 1;
            self.start -= self.leaf[self.index].len;
        } else if self.start > 0 {
            // The last piece of the previous leaf: the one ending at the
            // start of this one.
            self.seek(self.start, Bias::Left);
        } else {
            return None;
        }
        self.piece()
    }

    /// Go down from the root to the piece holding `offset` (at a
    /// boundary: the piece after it with `Bias::Right`, before it with
    /// `Bias::Left`), and return `offset`'s position inside that piece.
    #[inline]
    fn seek(&mut self, offset: usize, bias: Bias) -> usize {
        let mut node = self.root;
        let mut inner = offset;
        self.start = 0;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, rest) = find_entry(children, inner, |c| c.metrics.bytes, bias);
                    self.start += inner - rest;
                    node = &children[index].node;
                    inner = rest;
                }
                Node::Leaf(pieces) => {
                    self.leaf = pieces;
                    self.index = 0;
                    if !pieces.is_empty() {
                        let (index, rest) = find_entry(pieces, inner, |p| p.len, bias);
                        self.index = index;
                        self.start += inner - rest;
                        inner = rest;
                    }
                    return inner;
                }
            }
        }
    }
}

/// A reading position in a [`PieceTree`]: reads the text char by char,
/// forward with [`next`](Iterator::next) and back with
/// [`prev`](Self::prev), and looks without moving with [`peek`](Self::peek)
/// and [`peek_back`](Self::peek_back).
///
/// Made with [`PieceTree::scanner`]: one walk down the tree, O(log n).
/// After that every char is O(1): decoding inside a piece, and stepping
/// to the next or previous piece at its edge (O(1) in a leaf, a seek from
/// the root at a leaf's edge, see `Walk`). Nothing is allocated. A char
/// never spans two pieces (every piece is valid UTF-8 on its own), so a
/// char is always read from one.
///
/// It's an [`Iterator`] over the chars ahead, so `take_while`,
/// `position` and the rest work. Not a `DoubleEndedIterator`: that
/// trait's `next_back` takes from the *other end*, while `prev` steps
/// back from here.
///
/// ```
/// use texere::text::PieceTree;
///
/// let tree = PieceTree::from_str("héllo");
/// let mut scanner = tree.scanner(1).unwrap();
/// assert_eq!(scanner.next(), Some('é'));
/// assert_eq!(scanner.offset(), 3);
/// assert_eq!(scanner.peek_back(), Some('é'));
/// assert_eq!(scanner.prev(), Some('é'));
/// assert_eq!(scanner.prev(), Some('h'));
/// assert_eq!(scanner.prev(), None); // the start
/// ```
#[derive(Clone)]
pub struct Scanner<'a> {
    tree: &'a PieceTree,
    walk: Walk<'a>,
    /// The text of the walk's piece (`""` in an empty text), kept here so
    /// that reading a char doesn't look the piece up: it changes only
    /// when the walk steps.
    text: &'a str,
    /// The position in `text`: `0..=text.len()`, a char boundary. Between
    /// two pieces both forms are valid, the end of the left one and the
    /// start of the right one: the same offset. Each read turns to the
    /// piece on the side it reads (`turn_forward`, `turn_backward`), so
    /// the walk only steps when reading crosses an edge, and going back
    /// right after going forward costs nothing.
    inner: usize,
}

impl PieceTree {
    /// A [`Scanner`] at `offset`. One walk down the tree: the char
    /// boundary is checked in the piece the walk lands on.
    ///
    /// `inline(always)`: motions are generic, compiled in the caller's
    /// crate, and if this isn't inlined into them the scanner comes back
    /// through memory, which made a motion 1.4× slower (61 → 88 ns per
    /// cursor, see "Command budget" in docs/benchmarks.md). `#[inline]`
    /// alone is a hint LLVM dropped once the function grew.
    ///
    /// # Errors
    ///
    /// `offset` past the end, or inside a char (see [`PositionError`]).
    #[inline(always)]
    pub fn scanner(&self, offset: usize) -> Result<Scanner<'_>, PositionError> {
        if offset > self.len() {
            return Err(PositionError::OutOfBounds { offset, len: self.len() });
        }
        let (walk, inner) = self.walk(offset);
        let text = walk.piece().map_or("", |piece| self.piece_text(piece));
        if !text.is_char_boundary(inner) {
            return Err(PositionError::NotCharBoundary(offset));
        }
        Ok(Scanner { tree: self, walk, text, inner })
    }
}

impl<'a> Scanner<'a> {
    /// Where the scanner is: the offset of the char `next` would read.
    #[inline]
    pub fn offset(&self) -> usize {
        self.walk.start() + self.inner
    }

    /// The char ahead, without moving; `None` at the end of the text.
    ///
    /// `&mut self`, as `Peekable::peek`: at the end of a piece it turns
    /// to the next one, which changes no offset.
    #[inline]
    pub fn peek(&mut self) -> Option<char> {
        if self.inner == self.text.len() {
            self.turn_forward()?;
        }
        Some(char_at(self.text, self.inner))
    }

    /// The char behind, without moving; `None` at the start of the text.
    #[inline]
    pub fn peek_back(&mut self) -> Option<char> {
        if self.inner == 0 {
            self.turn_backward()?;
        }
        Some(char_before(self.text, self.inner))
    }

    /// Step back over the char behind and return it; `None` (and stay)
    /// at the start of the text.
    #[inline]
    pub fn prev(&mut self) -> Option<char> {
        let c = self.peek_back()?;
        self.inner -= c.len_utf8();
        Some(c)
    }

    /// At the end of a piece, turn to the start of the next one.
    /// `None` (nothing changes) at the end of the text.
    #[cold]
    fn turn_forward(&mut self) -> Option<()> {
        let piece = self.walk.next_piece()?;
        self.text = self.tree.piece_text(piece);
        self.inner = 0;
        Some(())
    }

    /// At the start of a piece, turn to the end of the previous one.
    /// `None` (nothing changes) at the start of the text.
    #[cold]
    fn turn_backward(&mut self) -> Option<()> {
        let piece = self.walk.prev_piece()?;
        self.text = self.tree.piece_text(piece);
        self.inner = self.text.len();
        Some(())
    }
}

/// The char starting at `at` in `text`, a char boundary before its end.
/// A byte below 0x80 is a whole char (ASCII, most text): one compare
/// instead of a UTF-8 decode.
#[inline]
fn char_at(text: &str, at: usize) -> char {
    let byte = text.as_bytes()[at];
    if byte < 0x80 {
        return char::from(byte);
    }
    text[at..].chars().next().expect("a char boundary before the end")
}

/// The char ending at `at` in `text`, a char boundary after its start.
#[inline]
fn char_before(text: &str, at: usize) -> char {
    let byte = text.as_bytes()[at - 1];
    if byte < 0x80 {
        return char::from(byte);
    }
    text[..at].chars().next_back().expect("a char boundary after the start")
}

impl Iterator for Scanner<'_> {
    type Item = char;

    /// Step over the char ahead and return it; `None` (and stay) at the
    /// end of the text.
    #[inline]
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.inner += c.len_utf8();
        Some(c)
    }
}

impl fmt::Debug for Scanner<'_> {
    /// Only the offset: the tree, the walk's leaf and the piece's text
    /// are how it reads, not where it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scanner").field("offset", &self.offset()).finish()
    }
}
