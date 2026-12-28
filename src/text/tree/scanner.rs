//! Reading the piece tree char by char in both directions: `Scanner`,
//! on top of `Walk`, which steps from piece to piece.
//!
//! The forward-only `Pieces` walk keeps, per level, an iterator over the
//! siblings still to come, and an iterator forgets what it has yielded.
//! `Walk` keeps a *path* instead: per level, the children and which one
//! it is in. From a path it can step to either neighbour.
//!
//! ```text
//!                  root  [ A | B | C ]            path[0] = (root's children, 1)
//!                              │
//!              B  [ B0 | B1 | B2 | B3 ]           path[1] = (B's children, 2)
//!                              │
//!     B2 (leaf)  [ p0 | p1 | p2 | p3 ]            leaf = B2's pieces, index = 3
//! ```

use arrayvec::ArrayVec;

use std::fmt;

use super::{find_entry, Child, Node, PieceTree};
use crate::text::piece::Piece;
use crate::text::position::{Bias, PositionError};

/// The deepest tree a walk can go down. With at least `MIN_ENTRIES`
/// children per node (2 in tests, 8 otherwise), 32 levels hold 2³²
/// pieces even in tests: far more than any test makes, and more than
/// memory holds at the release width. `grow_root` checks it in debug
/// builds; `descend` would panic rather than go wrong.
pub(super) const DEPTH: usize = 32;

/// A position at one piece of the tree, which can step to the piece
/// before or after it.
///
/// Stepping inside a leaf is O(1). Crossing to another leaf climbs to the
/// nearest level that has a sibling on that side, and goes down its
/// leftmost (or rightmost) branch: O(1) amortized over a long walk in
/// one direction, since a level changes only every few dozen pieces of
/// the one below it. Going back and forth across a boundary high in the
/// tree climbs the whole depth each time, O(depth); motions don't do
/// that.
pub(super) struct Walk<'a> {
    /// From the root down: the children of each internal node on the way
    /// and the index of the one the walk is in.
    path: ArrayVec<(&'a [Child], usize), DEPTH>,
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
    pub(super) fn walk(&self, offset: usize) -> (Walk<'_>, usize) {
        debug_assert!(offset <= self.len(), "walk: offset {offset} past the end");
        let mut walk = Walk { path: ArrayVec::new(), leaf: &[], index: 0, start: 0 };
        // At the end no piece starts at `offset`: lean left, onto the
        // end of the last piece.
        let bias = if offset < self.len() { Bias::Right } else { Bias::Left };
        let mut node = &*self.root;
        let mut inner = offset;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, rest) = find_entry(children, inner, |c| c.metrics.bytes, bias);
                    walk.start += inner - rest;
                    walk.push(children, index);
                    node = &children[index].node;
                    inner = rest;
                }
                Node::Leaf(pieces) => {
                    walk.leaf = pieces;
                    if !pieces.is_empty() {
                        let (index, rest) = find_entry(pieces, inner, |p| p.len, bias);
                        walk.index = index;
                        walk.start += inner - rest;
                        inner = rest;
                    }
                    return (walk, inner);
                }
            }
        }
    }
}

impl<'a> Walk<'a> {
    /// The current piece; `None` only in an empty document.
    pub(super) fn piece(&self) -> Option<&'a Piece> {
        self.leaf.get(self.index)
    }

    /// The document offset where the current piece starts.
    pub(super) fn start(&self) -> usize {
        self.start
    }

    /// Step to the next piece and return it, or return `None` (and stay)
    /// at the last one.
    pub(super) fn next_piece(&mut self) -> Option<&'a Piece> {
        let old = self.piece()?;
        if self.index + 1 < self.leaf.len() {
            self.index += 1;
        } else {
            // The deepest level with a child to the right; none: the end.
            let level = self.path.iter().rposition(|&(children, i)| i + 1 < children.len())?;
            self.path.truncate(level + 1);
            let (children, i) = &mut self.path[level];
            *i += 1;
            let node = &children[*i].node;
            self.descend(node, Side::Leftmost);
        }
        self.start += old.len;
        self.piece()
    }

    /// Step to the previous piece and return it, or return `None` (and
    /// stay) at the first one.
    pub(super) fn prev_piece(&mut self) -> Option<&'a Piece> {
        self.piece()?;
        if self.index > 0 {
            self.index -= 1;
        } else {
            // The deepest level with a child to the left; none: the start.
            let level = self.path.iter().rposition(|&(_, i)| i > 0)?;
            self.path.truncate(level + 1);
            let (children, i) = &mut self.path[level];
            *i -= 1;
            let node = &children[*i].node;
            self.descend(node, Side::Rightmost);
        }
        let new = self.piece().expect("a leaf below the root has pieces");
        self.start -= new.len;
        Some(new)
    }

    /// Go down from `node` to its first (or last) piece, recording the
    /// path.
    fn descend(&mut self, mut node: &'a Node, side: Side) {
        loop {
            match node {
                Node::Internal(children) => {
                    let index = match side {
                        Side::Leftmost => 0,
                        Side::Rightmost => children.len() - 1,
                    };
                    self.push(children, index);
                    node = &children[index].node;
                }
                Node::Leaf(pieces) => {
                    self.leaf = pieces;
                    self.index = match side {
                        Side::Leftmost => 0,
                        Side::Rightmost => pieces.len() - 1,
                    };
                    return;
                }
            }
        }
    }

    fn push(&mut self, children: &'a [Child], index: usize) {
        self.path
            .try_push((children, index))
            .expect("the tree is no deeper than DEPTH (checked in grow_root)");
    }
}

/// Which branch `descend` takes at every level.
#[derive(Clone, Copy)]
enum Side {
    Leftmost,
    Rightmost,
}

/// A reading position in a [`PieceTree`]: reads the text char by char,
/// forward with [`next`](Iterator::next) and back with
/// [`prev`](Self::prev), and looks without moving with [`peek`](Self::peek)
/// and [`peek_back`](Self::peek_back).
///
/// Made with [`PieceTree::scanner`]: one walk down the tree, O(log n).
/// After that every char is O(1): decoding inside a piece, and stepping
/// to the next or previous piece at its edge (amortized O(1), see
/// `Walk`). Nothing is allocated. A char never spans two pieces (every
/// piece is valid UTF-8 on its own), so a char is always read from one.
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
    /// # Errors
    ///
    /// `offset` past the end, or inside a char (see [`PositionError`]).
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
    /// Only the offset: the walk's path is a list of node slices.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scanner").field("offset", &self.offset()).finish()
    }
}
