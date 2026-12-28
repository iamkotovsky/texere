//! A piece *tree*: a B-tree whose leaves hold pieces in document order.
//!
//! Instead of keys, every internal node stores the [`Metrics`] (bytes,
//! line breaks) of each child, so finding an offset or a line skips
//! whole subtrees: O(log n) instead of the table's O(pieces).
//!
//! ```text
//!                 [ (16 bytes, 1 break) | (10 bytes, 2 breaks) ]
//!                       /                        \
//!   [ "Hello " "world\n" "fo" ]        [ "o\nbar" "\n" "baz" ]
//! ```

mod metrics;
mod scanner;

pub use scanner::Scanner;

use std::fmt;
use std::ops::Range;
use std::slice;
use std::sync::Arc;

use arrayvec::ArrayVec;

use super::buffer::{Buffer, BufferId};
use super::piece::Piece;
use super::position::{Bias, Point, PositionError};
use crate::change::{ApplyError, Patch, Operation, TextSource};
use metrics::Metrics;

/// The most entries a node holds: pieces in a leaf, children in an
/// internal node. A node that would get more splits in two.
///
/// Tests use 4: deep trees from a few dozen pieces, so splits and merges
/// run all the time. Other builds use a value tuned with benchmarks.
#[cfg(test)]
const MAX_ENTRIES: usize = 4;
#[cfg(not(test))]
const MAX_ENTRIES: usize = 16;

/// The fewest entries a node holds, except the root. A node that would
/// get fewer borrows from a neighbour or merges with it.
///
/// Half of `MAX_ENTRIES`, so that splitting a full node (plus the one
/// entry that overflowed it) gives two nodes that are both big enough,
/// and merging two too-small nodes gives one that isn't too big.
const MIN_ENTRIES: usize = MAX_ENTRIES / 2;

/// Room for entries in a node: more than `MAX_ENTRIES`, because an edit
/// overfills a node for a moment before it is fixed:
///
/// - an insert inside a piece adds two pieces to a leaf (left + new +
///   right), then the leaf splits (`split_if_overfull`): `MAX + 2`,
/// - `rebalance` merges a node with fewer than `MIN_ENTRIES` entries
///   into a neighbour, then splits the result: up to `MAX + MIN - 1`.
///
/// `MAX + MIN` covers both (`MIN` is at least 2). Too little room would
/// panic in `ArrayVec`, never corrupt memory.
const CAPACITY: usize = MAX_ENTRIES + MIN_ENTRIES;

/// A node's entries, stored inline in the node: one allocation per
/// node (its `Arc`) instead of two (the `Arc` and a `Vec`'s buffer), and
/// walking from a node to its entries is one pointer hop, not two.
type Entries<T> = ArrayVec<T, CAPACITY>;

/// A node of the tree. All leaves are at the same depth.
///
/// The root is exempt from `MIN_ENTRIES`: a root leaf may hold
/// `0..=MAX_ENTRIES` pieces (0 for an empty document), a root internal
/// node `2..=MAX_ENTRIES` children (with one child it would be removed
/// and the child would become the root).
///
/// A node doesn't store its own metrics: its parent does, in the
/// `Child` that points to it (and the tree, for the root). That way a
/// parent reads its children's metrics without visiting them.
#[derive(Debug, Clone)]
enum Node {
    /// `MIN_ENTRIES..=MAX_ENTRIES` pieces, in document order.
    Leaf(Entries<Piece>),
    /// `MIN_ENTRIES..=MAX_ENTRIES` children, in document order.
    Internal(Entries<Child>),
}

impl Node {
    /// Put the piece `new` at `offset` (relative to this node), and add
    /// `added` (the new text's metrics) to every child on the way down.
    ///
    /// Boundaries go left (`Bias::Left`): at the end of a piece, the walk
    /// goes into that piece, not into the one after it, possibly in
    /// another leaf. So the piece before the insert point is always at
    /// hand, and typing can extend it instead of adding a piece. The
    /// only offset that lands at the *start* of a piece is 0.
    ///
    /// ```text
    /// at the end of a piece:   [ab] + "c", extends if "c" follows "ab" in its buffer:
    ///                          [abc]      otherwise:  [ab] [c]
    /// inside a piece:          [abcd], insert "x" at 2:  [ab] [x] [cd]
    /// at offset 0:             [ab], insert "x":         [x] [ab]
    /// ```
    ///
    /// Returns the sibling this node split off if it got too many
    /// entries (see `split_if_overfull`). `buffers` is for its metrics.
    ///
    /// `Arc::make_mut` gives a mutable child, copying it first only if
    /// another tree still shares it.
    fn insert(
        &mut self,
        offset: usize,
        new: Piece,
        added: Metrics,
        buffers: &[Buffer],
    ) -> Option<Child> {
        match self {
            Node::Internal(children) => {
                let (index, inner) =
                    find_entry(children, offset, |c| c.metrics.bytes, Bias::Left);
                let child = &mut children[index];
                child.metrics += added;
                let sibling = Arc::make_mut(&mut child.node).insert(inner, new, added, buffers)?;
                put_sibling(children, index, sibling);
            }
            Node::Leaf(pieces) if pieces.is_empty() => {
                pieces.push(new); // only the root of an empty document
            }
            Node::Leaf(pieces) => {
                let (index, inner) = find_entry(pieces, offset, |p| p.len, Bias::Left);
                let piece = pieces[index];
                if inner == piece.len {
                    // At the end of `piece`: extend it if the new text
                    // was appended right after it in the same buffer.
                    if piece.buffer == new.buffer && piece.end() == new.start {
                        pieces[index].extend(&new);
                    } else {
                        pieces.insert(index + 1, new);
                    }
                } else if inner == 0 {
                    pieces.insert(index, new); // offset 0
                } else {
                    // Inside `piece`: split it into left + new + right.
                    let (left, right) = piece.split(&buffers[piece.buffer.index()], inner);
                    pieces[index] = left;
                    pieces.insert(index + 1, new);
                    pieces.insert(index + 2, right);
                }
            }
        }
        self.split_if_overfull()
    }

    /// One round of `PieceTree::delete`: remove the bytes from `start`
    /// up to `end` (relative to this node) that lie in the leaf holding
    /// `start`, and return the metrics of what was removed. Every child
    /// on the way down shrinks by exactly that.
    ///
    /// Requires `start < end` and `start` < this node's bytes. `end` may
    /// lie past this node; the part beyond it is left for later rounds.
    ///
    /// A cut inside one piece leaves one piece more, so like `insert`
    /// this may split the leaf and return a sibling, all the way up.
    ///
    /// A leaf that ends up with too few pieces (even none) is fixed by
    /// its parent, together with a neighbour (see `rebalance`); the
    /// parent may then be too small in turn, and so on up.
    fn delete(
        &mut self,
        start: usize,
        end: usize,
        buffers: &[Buffer],
    ) -> (Metrics, Option<Child>) {
        let removed = match self {
            Node::Internal(children) => {
                // `start` goes right: the child holding the first byte
                // to delete, not the one ending there.
                let (index, inner) =
                    find_entry(children, start, |c| c.metrics.bytes, Bias::Right);
                let child = &mut children[index];
                // Only what lies in this child; later rounds do the rest.
                let inner_end = (inner + (end - start)).min(child.metrics.bytes);
                let (removed, sibling) =
                    Arc::make_mut(&mut child.node).delete(inner, inner_end, buffers);
                child.metrics -= removed;
                if let Some(sibling) = sibling {
                    put_sibling(children, index, sibling);
                } else if children[index].node.entry_count() < MIN_ENTRIES {
                    rebalance(children, index);
                }
                removed
            }
            Node::Leaf(pieces) => cut(pieces, start, end, buffers),
        };
        (removed, self.split_if_overfull())
    }

    /// If this node has more than `MAX_ENTRIES` entries, keep the left
    /// half and return the right half as a new sibling, for the parent
    /// to put next to it (see `put_sibling`).
    ///
    /// How far over can a node be? A leaf gains up to two pieces from an
    /// insert (left + new + right) and one from a delete (a cut inside a
    /// piece); an internal node gains one child. Halving 5 or 6 entries
    /// gives halves of at least `MIN_ENTRIES`; the left one keeps the
    /// extra entry of an odd count.
    fn split_if_overfull(&mut self) -> Option<Child> {
        match self {
            Node::Leaf(pieces) if pieces.len() > MAX_ENTRIES => {
                let right: Entries<Piece> = pieces.drain(pieces.len().div_ceil(2)..).collect();
                Some(Child {
                    metrics: right.iter().map(piece_metrics).sum(),
                    node: Arc::new(Node::Leaf(right)),
                })
            }
            Node::Internal(children) if children.len() > MAX_ENTRIES => {
                let right: Entries<Child> = children.drain(children.len().div_ceil(2)..).collect();
                Some(Child {
                    // The sum of what the children already store.
                    metrics: right.iter().map(|c| c.metrics).sum(),
                    node: Arc::new(Node::Internal(right)),
                })
            }
            _ => None,
        }
    }

    /// Number of entries: pieces in a leaf, children in an internal node.
    fn entry_count(&self) -> usize {
        match self {
            Node::Leaf(pieces) => pieces.len(),
            Node::Internal(children) => children.len(),
        }
    }

    /// Move all of `other`'s entries to the end of this node's.
    ///
    /// Both must be the same kind of node, which siblings always are:
    /// all leaves are at the same depth.
    fn append(&mut self, other: Node) {
        match (self, other) {
            (Node::Leaf(pieces), Node::Leaf(more)) => pieces.extend(more),
            (Node::Internal(children), Node::Internal(more)) => children.extend(more),
            _ => unreachable!("siblings at different depths"),
        }
    }
}

/// Put `sibling`, which split off `children[index]`, right after it.
/// What moved into the sibling is no longer in the child, so the
/// child's metrics shrink by the sibling's.
fn put_sibling(children: &mut Entries<Child>, index: usize, sibling: Child) {
    children[index].metrics -= sibling.metrics;
    children.insert(index + 1, sibling);
}

/// Fix `children[index]`, which has fewer than `MIN_ENTRIES` entries,
/// together with a neighbour: the next child, or the previous one for
/// the last child. (A parent always has a second child: it had at least
/// `MIN_ENTRIES` before this round, and merging only happens below.)
///
/// The two are merged into one node, then split in half again if that
/// node is too big. Both textbook cases come out of this:
///
/// ```text
/// merge:   [a] + [b c]        → [a b c]             (≤ MAX_ENTRIES: one node,
///                                                    the parent loses a child)
/// borrow:  [a] + [b c d e]    → [a b c] [d e]       (> MAX_ENTRIES: two nodes,
///                                                    the neighbour lent one)
/// ```
///
/// The neighbour has at least `MIN_ENTRIES`, so the merged node does
/// too; and halves of more than `MAX_ENTRIES` have at least
/// `MIN_ENTRIES` each. So both results are valid.
fn rebalance(children: &mut Entries<Child>, index: usize) {
    let left_index = if index + 1 < children.len() { index } else { index - 1 };
    let right = children.remove(left_index + 1);
    let left = children.remove(left_index);
    let metrics = left.metrics + right.metrics;
    // Own the nodes: moves them out of their `Arc` if nothing else
    // shares them, clones them otherwise.
    let mut merged = Arc::unwrap_or_clone(left.node);
    merged.append(Arc::unwrap_or_clone(right.node));
    let sibling = merged.split_if_overfull();
    let merged_metrics = match &sibling {
        Some(sibling) => metrics - sibling.metrics,
        None => metrics,
    };
    children.insert(
        left_index,
        Child {
            metrics: merged_metrics,
            node: Arc::new(merged),
        },
    );
    if let Some(sibling) = sibling {
        children.insert(left_index + 1, sibling);
    }
}

/// An internal node's link to one child, with the child's metrics.
///
/// `Arc` so that nodes can be shared between versions of the tree:
/// cloning a tree only clones the root's `Arc`, and an edit copies just
/// the nodes on its path (`Arc::make_mut`). Not possible yet: the tree
/// is not `Clone` and its buffers are not shared (see "Snapshots and
/// `Arc`" in docs/design/text.md).
#[derive(Debug, Clone)]
struct Child {
    metrics: Metrics,
    node: Arc<Node>,
}

/// A document as a B-tree of pieces.
///
/// Same buffers as the table: buffer 0 holds the original text, the
/// others are append-only add buffers.
#[derive(Debug)]
pub struct PieceTree {
    buffers: Vec<Buffer>,
    root: Arc<Node>,
    /// The root's metrics: the whole document's. The root has no parent
    /// `Child` to keep them in, so the tree keeps them.
    metrics: Metrics,
    /// Add buffers, one per lane, as in the table: lane k is the buffer
    /// for the k-th insert of a `Patch`, so each cursor's typing stays
    /// contiguous. Created on demand; a plain `insert` uses lane 0.
    lanes: Vec<BufferId>,
}

impl PieceTree {
    /// An empty document.
    pub fn new() -> Self {
        Self::from_str("")
    }

    /// A document holding `text`, which becomes the original buffer.
    ///
    /// The whole text is one piece, so the tree starts as a single leaf.
    #[allow(clippy::should_implement_trait)] // FromStr can fail; this can't
    pub fn from_str(text: &str) -> Self {
        Self::from_buffer(Buffer::new(text))
    }

    /// A document whose text is all of `buffer`, as one piece.
    fn from_buffer(buffer: Buffer) -> Self {
        let len = buffer.text.len();
        let mut tree = Self {
            buffers: vec![buffer],
            root: Arc::new(Node::Leaf(Entries::new())),
            metrics: Metrics::default(),
            lanes: Vec::new(),
        };
        if len > 0 {
            // no empty pieces
            let piece = Piece::new(BufferId::new(0), &tree.buffers[0], 0, len);
            tree.metrics = piece_metrics(&piece);
            tree.root = Arc::new(Node::Leaf([piece].into_iter().collect()));
        }
        tree
    }

    /// Undo fragmentation: copy the text into one fresh buffer and make it
    /// a single piece again, as if the document had just been loaded.
    ///
    /// Edits cut a document into many small pieces (a document written in
    /// an editor ends up with one piece per 5 to 40 bytes), which makes
    /// reading slower and the tree deeper, and the add buffers keep every
    /// byte ever typed. Compacting fixes all three: one piece, one leaf,
    /// and the old buffers are dropped.
    ///
    /// O(n) in the document's length: one copy, and the newline offsets
    /// found again (with `memchr`), about the cost of loading the text.
    /// So it is for the editor to call at a good moment (when saving,
    /// when idle, or when the pieces get small), not after every edit.
    ///
    /// Undo is unaffected: a `Patch` keeps its own text and doesn't point
    /// into the buffers.
    pub fn compact(&mut self) {
        let mut buffer = Buffer::with_capacity(self.len());
        for chunk in self.chunks() {
            buffer.append(chunk);
        }
        *self = Self::from_buffer(buffer);
    }

    /// Length of the document in bytes. O(1).
    pub fn len(&self) -> usize {
        self.metrics.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of lines: line breaks + 1. O(1).
    ///
    /// Only `\n` counts as a line break. An empty document has one empty
    /// line, and a trailing `\n` starts an empty last line: `"a\n"` has
    /// 2 lines.
    pub fn line_count(&self) -> usize {
        self.metrics.line_breaks + 1
    }

    /// The line and column of byte `offset`.
    ///
    /// ```text
    /// "ab\ncd":  offset 1 → (0, 1)   offset 2 → (0, 2)  (the \n itself)
    ///            offset 3 → (1, 0)   offset 5 → (1, 2)  (end of document)
    /// ```
    ///
    /// Two walks down the tree, O(log n): `line_of_unchecked` for the line, then
    /// `line_start` for where it starts.
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset.
    pub fn offset_to_point(&self, offset: usize) -> Result<Point, PositionError> {
        self.check_position(offset)?;
        let line = self.line_of_unchecked(offset);
        let line_start = self.line_start(line).expect("the line of an offset exists");
        Ok(Point::new(line, offset - line_start))
    }

    /// The byte offset of `point`.
    ///
    /// Valid columns go from 0 up to the end of the line: the position of
    /// its `\n`, or the end of the document on the last line.
    ///
    /// # Errors
    ///
    /// - `LineOutOfBounds` if the line doesn't exist,
    /// - `ColumnOutOfBounds` if the column is past the end of the line,
    /// - `NotCharBoundary` if the column falls inside a character.
    pub fn point_to_offset(&self, point: Point) -> Result<usize, PositionError> {
        let line_start = self
            .line_start(point.line)
            .ok_or(PositionError::LineOutOfBounds {
                line: point.line,
                line_count: self.line_count(),
            })?;
        let column_error = PositionError::ColumnOutOfBounds {
            line: point.line,
            byte_col: point.byte_col,
        };
        let offset = line_start
            .checked_add(point.byte_col)
            .filter(|&offset| offset <= self.len())
            .ok_or(column_error.clone())?;
        self.check_position(offset)?;
        // Past the end of the line, the offset lands on a later line.
        if self.line_of_unchecked(offset) != point.line {
            return Err(column_error);
        }
        Ok(offset)
    }

    /// The line `offset` is on: the number of `\n`s before it. `None` past
    /// the end of the document.
    ///
    /// An offset inside a char is fine: its line doesn't depend on char
    /// boundaries. One walk down the tree, O(log n), without the checks
    /// `offset_to_point` makes.
    ///
    /// ```text
    /// "ab\ncd":  line_of(2) = 0 (the \n ends line 0)   line_of(3) = 1   line_of(9) = None
    /// ```
    pub fn line_of(&self, offset: usize) -> Option<usize> {
        (offset <= self.len()).then(|| self.line_of_unchecked(offset))
    }

    /// Where `line` starts and ends, without its `\n` (the last line ends
    /// at the document end). `None` if there is no such line.
    ///
    /// ```text
    /// "ab\ncd\n":  line 0 → 0..2   line 1 → 3..5   line 2 → 6..6 (empty)   line 3 → None
    /// ```
    ///
    /// Two walks down the tree, O(log n). Both ends are char boundaries.
    pub fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let start = self.line_start(line)?;
        let end = self.line_start(line + 1).map_or(self.len(), |next| next - 1);
        Some(start..end)
    }

    /// The line `offset` is on: the number of `\n` before it.
    ///
    /// Seeks by bytes and adds up line breaks: at each internal node, the
    /// line breaks of the children it skips; in the leaf, the `\n`s in
    /// the pieces (and the part of a piece) before the offset.
    ///
    /// Requires `offset <= len`. Boundaries go left, so that `len` itself
    /// (the end of the last child) can be sought; at a boundary both
    /// sides give the same count anyway.
    fn line_of_unchecked(&self, offset: usize) -> usize {
        let mut node = &*self.root;
        let mut offset = offset;
        let mut line = 0;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Left);
                    line += children[..index]
                        .iter()
                        .map(|c| c.metrics.line_breaks)
                        .sum::<usize>();
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(pieces) => {
                    // Whole pieces before `offset` add their stored count;
                    // only the piece holding it is searched.
                    for piece in pieces {
                        if offset == 0 {
                            break;
                        }
                        if offset >= piece.len {
                            line += piece.line_breaks();
                            offset -= piece.len;
                        } else {
                            let buffer = &self.buffers[piece.buffer.index()];
                            line += buffer.newlines_in(piece.start..piece.start + offset).len();
                            break;
                        }
                    }
                    return line;
                }
            }
        }
    }

    /// The offset where `line` starts, or `None` if there is no such
    /// line. Line `k` starts right after the `k`-th `\n` (counting from
    /// 1), so this looks for `\n` number `k - 1` counting from 0.
    ///
    /// ```text
    /// "ab\ncd":  line 0 → 0   line 1 → 3   line 2 → None
    /// ```
    ///
    /// One walk down the tree, O(log n): seeks by line breaks and adds up
    /// bytes, the mirror of `line_of`. `Bias::Right` because the wanted
    /// `\n` is *in* the entry, so entries without line breaks are skipped.
    /// In the piece holding it, one binary search in its buffer.
    pub fn line_start(&self, line: usize) -> Option<usize> {
        if line == 0 {
            return Some(0);
        }
        if line > self.metrics.line_breaks {
            return None;
        }
        let mut node = &*self.root;
        let mut newline = line - 1; // which `\n`, counting from 0
        let mut offset = 0;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, newline, |c| c.metrics.line_breaks, Bias::Right);
                    offset += children[..index].iter().map(|c| c.metrics.bytes).sum::<usize>();
                    node = &children[index].node;
                    newline = inner;
                }
                Node::Leaf(pieces) => {
                    for piece in pieces {
                        // Skip pieces by their stored count; search only
                        // the piece that holds the wanted `\n`.
                        if newline < piece.line_breaks() {
                            let at = self.buffers[piece.buffer.index()]
                                .nth_newline_from(piece.start, newline)
                                .expect("the piece holds this newline");
                            return Some(offset + (at - piece.start) + 1);
                        }
                        newline -= piece.line_breaks();
                        offset += piece.len;
                    }
                    unreachable!("the metrics promised this newline");
                }
            }
        }
    }

    /// Is `offset` a valid position: inside the document and not inside
    /// a char? Like `str::is_char_boundary`.
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        match self.locate(offset) {
            // Piece starts are always boundaries (invariant).
            Some((piece, inner)) => inner == 0 || self.piece_text(&piece).is_char_boundary(inner),
            None => offset == self.len(),
        }
    }

    /// The smallest char boundary after `offset`: where the cursor goes
    /// when it moves one char right. `None` at or past the document end.
    ///
    /// Works for *any* offset, even one inside a char, so it never
    /// fails: its result is always a valid position.
    ///
    /// ```text
    /// "aé🦀":  boundaries 0, 1, 3, 7
    /// next(0) = 1   next(1) = 3   next(2) = 3 (inside é)   next(7) = None
    /// ```
    pub fn next_char_boundary(&self, offset: usize) -> Option<usize> {
        let (piece, inner) = self.locate(offset)?;
        let text = self.piece_text(&piece);
        // The piece ends on a boundary, so this always finds one.
        let next = (inner + 1..=text.len()).find(|&i| text.is_char_boundary(i))?;
        Some(offset - inner + next)
    }

    /// The largest char boundary before `offset`: where the cursor goes
    /// when it moves one char left. `None` at the document start.
    ///
    /// Like `next_char_boundary`, it works for any offset and never
    /// fails. (Past the document end that is the document end.)
    ///
    /// ```text
    /// "aé🦀":  boundaries 0, 1, 3, 7
    /// prev(7) = 3   prev(3) = 1   prev(2) = 1 (inside é)   prev(0) = None
    /// ```
    pub fn prev_char_boundary(&self, offset: usize) -> Option<usize> {
        if offset == 0 {
            return None;
        }
        if offset > self.len() {
            return Some(self.len());
        }
        // Locate the byte just before `offset`: that char may start in the
        // previous piece (even the previous leaf) when `offset` is on a
        // piece boundary.
        let (piece, inner) = self.locate(offset - 1)?;
        let text = self.piece_text(&piece);
        // Offset 0 of the piece is a boundary, so this always finds one.
        let prev = (0..=inner).rev().find(|&i| text.is_char_boundary(i))?;
        Some(offset - 1 - inner + prev)
    }

    /// Snap `offset` to the nearest valid position instead of failing.
    ///
    /// - past the document end → the document end,
    /// - inside a char → its start (`Bias::Left`) or end (`Bias::Right`),
    /// - already valid → unchanged.
    ///
    /// For positions from outside that should be fixed rather than
    /// rejected, e.g. a mouse click mapped into the middle of a char.
    ///
    /// ```text
    /// "aé🦀":  clip(2, Left) = 1   clip(2, Right) = 3   clip(99, _) = 7
    /// ```
    pub fn clip(&self, offset: usize, bias: Bias) -> usize {
        if offset >= self.len() {
            return self.len();
        }
        if self.is_char_boundary(offset) {
            return offset;
        }
        let snapped = match bias {
            Bias::Left => self.prev_char_boundary(offset),
            Bias::Right => self.next_char_boundary(offset),
        };
        snapped.expect("inside a char there is a boundary on both sides")
    }

    /// Snap `point` to the nearest valid position instead of failing.
    ///
    /// - below the last line → the document end,
    /// - past the end of its line → the line end (before its `\n`),
    /// - inside a char → its start (`Bias::Left`) or end (`Bias::Right`),
    /// - already valid → unchanged.
    ///
    /// For clicks past the end of a line or below the last line.
    ///
    /// ```text
    /// "ab\né":  (0, 9) → (0, 2)    (1, 1) Left → (1, 0)    (5, 0) → (1, 2)
    /// ```
    pub fn clip_point(&self, point: Point, bias: Bias) -> Point {
        let Some(line) = self.line_range(point.line) else {
            return self
                .offset_to_point(self.len())
                .expect("the document end is a valid position");
        };
        let offset = line.start.saturating_add(point.byte_col).min(line.end);
        // Line starts and ends are char boundaries, so snapping stays
        // on the same line.
        let offset = self.clip(offset, bias);
        Point::new(point.line, offset - line.start)
    }

    /// The document's text as `&str` chunks, one per piece, in order.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.pieces().map(|piece| self.piece_text(piece))
    }

    /// The text in `range` as `&str` chunks, in order, without copying.
    /// Each chunk is (part of) one piece; there are no empty chunks.
    ///
    /// ```text
    /// pieces:  [> ] [hello] [,] [ world] [!]
    /// 3..10:          ello   ,   w          → "ello", ",", " w"
    /// ```
    ///
    /// O(log n) to find the start, then O(1) per chunk (amortized: the
    /// walk climbs the tree only between leaves).
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn chunks_in(
        &self,
        range: Range<usize>,
    ) -> Result<impl Iterator<Item = &str>, PositionError> {
        self.check_range(&range)?;
        let Range { start, end } = range;
        // An empty range may sit at the document end, where there is no
        // piece to start from.
        let (pieces, mut skip) = if start < end {
            Pieces::from_offset(&self.root, start)
        } else {
            (Pieces::empty(), 0)
        };
        let mut remaining = end - start;
        Ok(pieces.map_while(move |piece| {
            if remaining == 0 {
                return None; // past the end of the range: stop the walk
            }
            // Cut the first piece at the start (`skip`), the last one at
            // the end (`remaining`).
            let text = self.piece_text(piece);
            let to = (skip + remaining).min(text.len());
            let chunk = &text[skip..to];
            remaining -= chunk.len();
            skip = 0;
            Some(chunk)
        }))
    }

    /// The text in `range`, copied into a `String`.
    ///
    /// # Errors
    ///
    /// See [`PositionError`].
    pub fn slice(&self, range: Range<usize>) -> Result<String, PositionError> {
        Ok(self.chunks_in(range)?.collect())
    }

    /// All pieces in document order.
    fn pieces(&self) -> Pieces<'_> {
        Pieces::new(&self.root)
    }

    /// Find the piece containing `offset`, and the offset inside it.
    /// `None` for `offset >= len` (there is no piece at the end).
    ///
    /// Walks from the root down to a leaf. At each internal node it
    /// subtracts the bytes of the children it skips, so the offset
    /// becomes relative to the child it enters. O(depth · MAX_ENTRIES).
    ///
    /// Same rule as the table: an offset on a boundary belongs to the
    /// piece that starts there, so `inner == 0` means "at a boundary".
    fn locate(&self, offset: usize) -> Option<(Piece, usize)> {
        if offset >= self.len() {
            return None;
        }
        let mut node = &*self.root;
        let mut offset = offset;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Right);
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(pieces) => {
                    let (index, inner) = find_entry(pieces, offset, |p| p.len, Bias::Right);
                    return Some((pieces[index], inner));
                }
            }
        }
    }

    /// Insert `text` at byte `offset`.
    ///
    /// The text is appended to the add buffer of lane 0 (see `apply` for
    /// lanes), and a piece for it goes into the leaf at `offset` (see
    /// `Node::insert`). Every node on the way down grows by exactly the
    /// new text's metrics, so the summaries are updated on the way
    /// without recounting anything.
    ///
    /// A node that gets too many entries splits, and its parent takes the
    /// new sibling, which may make the parent split in turn, up to the
    /// root. If the root splits, the tree grows a level: a new
    /// root above the old root and its sibling. This is the only way
    /// the tree gets deeper, and it adds a level above *all* leaves at
    /// once, so they stay at the same depth.
    ///
    /// # Errors
    ///
    /// `OutOfBounds` or `NotCharBoundary` for an invalid offset; the
    /// tree is unchanged then.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), PositionError> {
        self.check_position(offset)?;
        self.insert_in_lane(offset, text, 0);
        Ok(())
    }

    /// `insert` without checking `offset`, appending the text to the add
    /// buffer of `lane`. The caller has checked that `offset` is a char
    /// boundary in the document: `insert` just before, `apply` for the
    /// whole patch at once (see there why that matters).
    fn insert_in_lane(&mut self, offset: usize, text: &str, lane: usize) {
        debug_assert_eq!(self.check_position(offset), Ok(()));
        if text.is_empty() {
            return;
        }
        let buffer = self.lane_buffer(lane);
        let new = Piece::append(buffer, &mut self.buffers[buffer.index()], text);
        let added = piece_metrics(&new);
        self.metrics += added;
        let root = Arc::make_mut(&mut self.root);
        if let Some(sibling) = root.insert(offset, new, added, &self.buffers) {
            self.grow_root(sibling);
        }
    }

    /// Put a new root above the old root and `sibling`, the right half
    /// that split off it.
    ///
    /// ```text
    /// before:  root ─ sibling        after:      new root
    ///                                           /        \
    ///                                        root      sibling
    /// ```
    fn grow_root(&mut self, sibling: Child) {
        let left = Child {
            metrics: self.metrics - sibling.metrics,
            // Take the old root out, leaving a placeholder for a moment.
            node: std::mem::replace(&mut self.root, Arc::new(Node::Leaf(Entries::new()))),
        };
        self.root = Arc::new(Node::Internal([left, sibling].into_iter().collect()));
        debug_assert!(
            self.depth() <= scanner::DEPTH,
            "a tree deeper than a walk can follow"
        );
    }

    /// Apply `patch` to this document, in place.
    ///
    /// Walks the operations front to back with `pos`, a position in the
    /// document *as edited so far*: everything before `pos` already
    /// matches the new document, everything after it is still old.
    ///
    /// ```text
    /// "hello world", Retain(5) Insert("!") Retain(6) Insert("!"):
    ///   Retain(5)    pos 0 → 5
    ///   Insert("!")  insert at 5, pos → 6     "hello! world"
    ///   Retain(6)    pos → 12
    ///   Insert("!")  insert at 12, pos → 13   "hello! world!"
    /// ```
    ///
    /// Each operation is one `insert` or `delete`, O(log n), so a change
    /// with k operations costs O(k · log n), not O(n) as rebuilding would.
    ///
    /// # Errors
    ///
    /// The same as [`Patch::apply`]: the change must be made for this
    /// document. Everything is checked before anything is modified, so
    /// on error nothing changes.
    ///
    /// # Lanes
    ///
    /// The k-th insert goes to the add buffer of lane k. With N cursors
    /// typing, each cursor then appends to its own buffer and its piece
    /// keeps growing, instead of N new pieces per keystroke.
    ///
    /// # Checked once
    ///
    /// `check_patch` checks every boundary of the patch up front, so the
    /// edits skip the checks `insert` and `delete` would repeat. Every
    /// check walks down from the root; with many cursors the checks of
    /// one pass have pushed the earlier leaves out of the cache before the
    /// next pass comes back to them, so repeating them cost much more
    /// than their instructions.
    ///
    /// The early checks stay valid while the patch is applied: everything
    /// before `pos` is new text whose ends are boundaries, everything
    /// after it is old text, checked in the old document.
    pub fn apply(&mut self, patch: &Patch) -> Result<(), ApplyError> {
        self.check_patch(patch)?;

        let mut pos = 0;
        let mut lane = 0;
        for op in patch.ops() {
            match op {
                Operation::Retain(n) => pos += n,
                Operation::Delete(n) => self.delete_unchecked(pos..pos + n),
                Operation::Insert(text) => {
                    self.insert_in_lane(pos, text, lane);
                    pos += text.len();
                    lane += 1;
                }
            }
        }
        Ok(())
    }

    /// Check that `patch` fits this document: the right length, and
    /// every Retain/Delete ends on a char boundary (in the old document).
    fn check_patch(&self, patch: &Patch) -> Result<(), ApplyError> {
        if patch.len_before() != self.len() {
            return Err(ApplyError::LengthMismatch {
                expected: patch.len_before(),
                actual: self.len(),
            });
        }
        // The end of every Retain and Delete, in the old document.
        let ends = patch.ops().scan(0, |old, op| {
            if let Operation::Retain(n) | Operation::Delete(n) = op {
                *old += n;
                Some(Some(*old))
            } else {
                Some(None)
            }
        });
        match self.first_non_boundary(ends.flatten()) {
            Some(offset) => Err(ApplyError::NotCharBoundary(offset)),
            None => Ok(()),
        }
    }

    /// The first of `offsets` (ascending, at most the length) that is not
    /// a char boundary, or `None` if all are.
    ///
    /// Like `is_char_boundary` for each offset, but it remembers the leaf
    /// of the last one: the next offset, if it is in the same leaf, is
    /// found by scanning that leaf's pieces instead of walking down from
    /// the root again. (A backspace patch checks the end of a Retain and
    /// of a Delete one byte apart: one walk for both.)
    fn first_non_boundary(&self, offsets: impl IntoIterator<Item = usize>) -> Option<usize> {
        let mut leaf: &[Piece] = &[];
        let mut leaf_start = 0; // document offset of the leaf's first byte
        let mut leaf_end = 0; // and just past its last
        for offset in offsets {
            debug_assert!(offset >= leaf_start && offset <= self.len());
            if offset >= self.len() {
                continue; // the end is always a boundary
            }
            if offset >= leaf_end {
                (leaf, leaf_start, leaf_end) = self.leaf_at(offset);
            }
            let (index, inner) = find_entry(leaf, offset - leaf_start, |p| p.len, Bias::Right);
            // Piece starts are always boundaries (invariant).
            if inner != 0 && !self.piece_text(&leaf[index]).is_char_boundary(inner) {
                return Some(offset);
            }
        }
        None
    }

    /// The pieces of the leaf holding byte `offset` (< the length), and
    /// the document offsets where the leaf starts and ends.
    fn leaf_at(&self, offset: usize) -> (&[Piece], usize, usize) {
        let mut node = &*self.root;
        let mut inner = offset;
        let mut bytes = self.len(); // of `node`
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, rest) =
                        find_entry(children, inner, |c| c.metrics.bytes, Bias::Right);
                    node = &children[index].node;
                    bytes = children[index].metrics.bytes;
                    inner = rest;
                }
                Node::Leaf(pieces) => {
                    let start = offset - inner;
                    return (pieces, start, start + bytes);
                }
            }
        }
    }

    /// The add buffer of `lane`, creating lanes up to it if needed.
    fn lane_buffer(&mut self, lane: usize) -> BufferId {
        while self.lanes.len() <= lane {
            let id = BufferId::new(self.buffers.len());
            self.buffers.push(Buffer::new(""));
            self.lanes.push(id);
        }
        self.lanes[lane]
    }

    /// Delete the bytes in `range`.
    ///
    /// Works in rounds: each round removes the part of the range that
    /// lies in one leaf (the leaf holding `range.start`), then the range
    /// shrinks by what was removed, until it is empty. Each round changes
    /// a single leaf, which keeps fixing the tree's shape simple.
    /// O(k · log n) for a range over k leaves.
    ///
    /// Merges can leave the root with a single child; then that child
    /// becomes the root (`shrink_root`), the only way the tree gets
    /// shallower. Like growing, it changes the depth of all leaves at once.
    ///
    /// # Errors
    ///
    /// `ReversedRange`, `OutOfBounds` or `NotCharBoundary`; the tree is
    /// unchanged then.
    pub fn delete(&mut self, range: Range<usize>) -> Result<(), PositionError> {
        self.check_range(&range)?;
        self.delete_unchecked(range);
        Ok(())
    }

    /// `delete` without checking `range`: the caller has checked that it
    /// is ordered and both ends are char boundaries in the document.
    fn delete_unchecked(&mut self, range: Range<usize>) {
        debug_assert_eq!(self.check_range(&range), Ok(()));
        let Range { start, mut end } = range;
        while start < end {
            let root = Arc::make_mut(&mut self.root);
            let (removed, sibling) = root.delete(start, end, &self.buffers);
            self.metrics -= removed;
            end -= removed.bytes;
            if let Some(sibling) = sibling {
                self.grow_root(sibling); // after the metrics update: it uses them
            } else {
                self.shrink_root();
            }
        }
    }

    /// While the root is an internal node with a single child, make that
    /// child the root. (Cloning the `Arc` is cheap; the old root is
    /// dropped.)
    fn shrink_root(&mut self) {
        loop {
            let only_child = match &*self.root {
                Node::Internal(children) if children.len() == 1 => Arc::clone(&children[0].node),
                _ => return,
            };
            self.root = only_child;
        }
    }

    /// Check that `range` is ordered and both ends are valid positions.
    fn check_range(&self, range: &Range<usize>) -> Result<(), PositionError> {
        let &Range { start, end } = range;
        if start > end {
            return Err(PositionError::ReversedRange { start, end });
        }
        self.check_position(start)?;
        self.check_position(end)
    }

    /// Check that `offset` is in bounds and on a char boundary.
    ///
    /// Piece boundaries are always char boundaries (invariant), so only
    /// an offset inside a piece needs looking at its text.
    fn check_position(&self, offset: usize) -> Result<(), PositionError> {
        if offset > self.len() {
            return Err(PositionError::OutOfBounds {
                offset,
                len: self.len(),
            });
        }
        if let Some((piece, inner)) = self.locate(offset)
            && inner != 0
            && !self.buffers[piece.buffer.index()]
                .text
                .is_char_boundary(piece.start + inner)
        {
            return Err(PositionError::NotCharBoundary(offset));
        }
        Ok(())
    }

    /// How many levels the tree has, the leaves included. Every leaf is
    /// at the same depth, so the leftmost branch tells.
    fn depth(&self) -> usize {
        let mut node = &*self.root;
        let mut depth = 1;
        while let Node::Internal(children) = node {
            node = &children[0].node;
            depth += 1;
        }
        depth
    }

    /// The text a piece points to.
    fn piece_text(&self, piece: &Piece) -> &str {
        &self.buffers[piece.buffer.index()].text[piece.start..piece.end()]
    }

    /// Panics if an invariant is broken. For tests.
    ///
    /// - buffers: `newlines` in sync with `text`; lanes point to add
    ///   buffers that exist,
    /// - shape: all leaves at the same depth; every node but the root has
    ///   `MIN_ENTRIES..=MAX_ENTRIES` entries; a root leaf at most
    ///   `MAX_ENTRIES`, a root internal node `2..=MAX_ENTRIES`,
    /// - pieces: non-empty, inside their buffer, on char boundaries, with
    ///   the right count of line breaks,
    /// - metrics: every stored metrics (each `Child`'s and the tree's)
    ///   equals the metrics recomputed from the pieces below it.
    #[cfg(test)]
    fn check_invariants(&self) {
        for buffer in &self.buffers {
            let actual: Vec<usize> = buffer.text.match_indices('\n').map(|(i, _)| i).collect();
            assert_eq!(buffer.newlines, actual, "newlines out of sync with text");
        }
        for lane in &self.lanes {
            let index = lane.index();
            assert!(index > 0 && index < self.buffers.len(), "bad lane {lane:?}");
        }
        let mut leaf_depths = Vec::new();
        let metrics = self.check_node(&self.root, 1, true, &mut leaf_depths);
        assert_eq!(self.metrics, metrics, "tree metrics out of sync");
        assert!(
            leaf_depths.windows(2).all(|w| w[0] == w[1]),
            "leaves at different depths: {leaf_depths:?}"
        );
    }

    /// `check_invariants` for one node at `depth` (the root is at 1):
    /// checks it and everything below it, records the depth of every
    /// leaf, and returns the node's metrics, recomputed from its pieces.
    #[cfg(test)]
    fn check_node(
        &self,
        node: &Node,
        depth: usize,
        is_root: bool,
        leaf_depths: &mut Vec<usize>,
    ) -> Metrics {
        let entries = match node {
            Node::Leaf(pieces) => pieces.len(),
            Node::Internal(children) => children.len(),
        };
        let allowed = match (node, is_root) {
            (_, false) => MIN_ENTRIES..=MAX_ENTRIES,
            (Node::Leaf(_), true) => 0..=MAX_ENTRIES,
            (Node::Internal(_), true) => 2..=MAX_ENTRIES,
        };
        assert!(
            allowed.contains(&entries),
            "node with {entries} entries at depth {depth} (root: {is_root})"
        );

        let mut metrics = Metrics::default();
        match node {
            Node::Leaf(pieces) => {
                leaf_depths.push(depth);
                for piece in pieces {
                    assert!(piece.len > 0, "empty piece {piece:?}");
                    let text = &self.buffers[piece.buffer.index()].text;
                    assert!(piece.end() <= text.len(), "piece {piece:?} past buffer end");
                    assert!(text.is_char_boundary(piece.start), "{piece:?} start");
                    assert!(text.is_char_boundary(piece.end()), "{piece:?} end");
                    let line_breaks = self.buffers[piece.buffer.index()]
                        .newlines_in(piece.start..piece.end())
                        .len();
                    assert_eq!(piece.line_breaks(), line_breaks, "stale line breaks in {piece:?}");
                    metrics += piece_metrics(piece);
                }
            }
            Node::Internal(children) => {
                for child in children {
                    let actual = self.check_node(&child.node, depth + 1, false, leaf_depths);
                    assert_eq!(child.metrics, actual, "child metrics out of sync at depth {depth}");
                    metrics += actual;
                }
            }
        }
        metrics
    }
}

/// Remove bytes `start..end` (relative to the leaf) from a leaf's
/// pieces, in place, and return the metrics of what was removed. Each
/// piece keeps what lies outside the range: all of it, a left part, a
/// right part, both (a cut inside one piece), or nothing.
///
/// ```text
/// [ab] [cdef] [gh], cut 3..7:   [ab] [c] [h]
/// [abcdef],         cut 2..4:   [ab] [ef]     (one piece more)
/// ```
///
/// `end` may lie past the leaf: everything from `start` on goes then.
///
/// Only the pieces the range touches are looked at after the first
/// one: the pieces before it are skipped by their length, the ones
/// after it are only moved left once, when whole pieces disappear. The
/// removed metrics are summed from the touched pieces, so the leaf's
/// metrics need no recount.
///
/// Requires `start < end` and `start` < the leaf's bytes: an empty cut
/// inside a piece would split it for nothing.
fn cut(pieces: &mut Entries<Piece>, start: usize, end: usize, buffers: &[Buffer]) -> Metrics {
    debug_assert!(start < end);
    // The first piece that ends after `start`: the first one touched.
    let mut index = 0;
    let mut piece_start = 0;
    while piece_start + pieces[index].len <= start {
        piece_start += pieces[index].len;
        index += 1;
    }

    let piece = pieces[index];
    let piece_end = piece_start + piece.len;
    let buffer = &buffers[piece.buffer.index()];
    if piece_start < start && end < piece_end {
        // Inside one piece: it splits into what is left on each side.
        let left = piece.slice(buffer, 0..start - piece_start);
        let right = piece.slice(buffer, end - piece_start..piece.len);
        pieces[index] = left;
        pieces.insert(index + 1, right);
        return piece_metrics(&piece) - piece_metrics(&left) - piece_metrics(&right);
    }

    let mut removed = Metrics::default();
    if piece_start < start {
        // The range starts inside this piece: keep its left part.
        let left = piece.slice(buffer, 0..start - piece_start);
        removed += piece_metrics(&piece) - piece_metrics(&left);
        pieces[index] = left;
        piece_start = piece_end;
        index += 1;
    }
    // Whole pieces inside the range go.
    let first_gone = index;
    while index < pieces.len() && piece_start + pieces[index].len <= end {
        removed += piece_metrics(&pieces[index]);
        piece_start += pieces[index].len;
        index += 1;
    }
    if index < pieces.len() && piece_start < end {
        // The range ends inside this piece: keep its right part.
        let piece = pieces[index];
        let right = piece.slice(&buffers[piece.buffer.index()], end - piece_start..piece.len);
        removed += piece_metrics(&piece) - piece_metrics(&right);
        pieces[index] = right;
    }
    pieces.drain(first_gone..index);
    removed
}

/// The metrics of one piece: its length and its stored line breaks.
/// O(1): the piece counted its `\n`s when it was made.
fn piece_metrics(piece: &Piece) -> Metrics {
    Metrics {
        bytes: piece.len,
        line_breaks: piece.line_breaks(),
    }
}

/// Find the entry containing `offset` in a node's entries, where `size`
/// says how much of the offset each entry covers. Returns the entry's
/// index and the offset inside it.
///
/// `bias` says where an offset on a boundary between two entries goes:
/// - `Right`: to the entry that starts there (`offset < size`). For
///   reading: the piece at the offset. Requires `offset` < total size.
/// - `Left`: to the entry that ends there (`offset <= size`), so the
///   inner offset equals that entry's size. For inserting: the piece
///   before the offset, which typing can extend. Requires `offset` <=
///   total size and at least one entry.
///
/// The same scan works for children (`size` = their bytes, or later
/// their line breaks) and pieces. The caller checks the bounds; an
/// offset past the end is a bug.
fn find_entry<T>(
    entries: &[T],
    mut offset: usize,
    size: impl Fn(&T) -> usize,
    bias: Bias,
) -> (usize, usize) {
    for (index, entry) in entries.iter().enumerate() {
        let size = size(entry);
        let inside = match bias {
            Bias::Left => offset <= size,
            Bias::Right => offset < size,
        };
        if inside {
            return (index, offset);
        }
        offset -= size;
    }
    unreachable!("offset past the end of the node's entries");
}

/// Iterator over a tree's pieces in document order: a depth-first walk
/// that keeps its position in an explicit stack instead of recursing,
/// so it can stop after each piece and go on when asked.
///
/// ```text
///          root            stack: [ root's children still to visit,
///         /    \                    that child's children still to visit,
///       n1      n2                  … one level per entry ]
///      /  \    /  \        leaf:  the current leaf's pieces still to visit
///     l1  l2  l3  l4
/// ```
///
/// When the current leaf runs out, the deepest level with children left
/// gives the next child, and the walk goes down its leftmost path to
/// the next leaf. Levels with nothing left are popped. Memory: one
/// slice iterator per level, O(depth); no allocation per piece.
struct Pieces<'a> {
    stack: Vec<slice::Iter<'a, Child>>,
    leaf: slice::Iter<'a, Piece>,
}

impl<'a> Pieces<'a> {
    /// All pieces, from the first one.
    fn new(root: &'a Node) -> Self {
        let mut pieces = Self::empty();
        pieces.descend(root);
        pieces
    }

    /// An iterator that yields nothing.
    fn empty() -> Self {
        Self {
            stack: Vec::new(),
            leaf: [].iter(),
        }
    }

    /// The pieces from the one containing byte `offset` to the end, and
    /// the offset inside that first piece. Requires `offset` < the
    /// document length.
    ///
    /// Seeks like `PieceTree::locate`, but at each internal node pushes
    /// the children to the *right* of the one it enters: exactly what is
    /// left to visit after that child. From there `next` goes on as if
    /// the walk had started at the first piece and come this far.
    fn from_offset(root: &'a Node, mut offset: usize) -> (Self, usize) {
        let mut pieces = Self::empty();
        let mut node = root;
        loop {
            match node {
                Node::Internal(children) => {
                    let (index, inner) =
                        find_entry(children, offset, |c| c.metrics.bytes, Bias::Right);
                    pieces.stack.push(children[index + 1..].iter());
                    node = &children[index].node;
                    offset = inner;
                }
                Node::Leaf(leaf) => {
                    let (index, inner) = find_entry(leaf, offset, |p| p.len, Bias::Right);
                    pieces.leaf = leaf[index..].iter();
                    return (pieces, inner);
                }
            }
        }
    }

    /// Go down the leftmost path from `node` to a leaf, pushing the
    /// remaining children of every internal node on the way.
    fn descend(&mut self, mut node: &'a Node) {
        loop {
            match node {
                Node::Internal(children) => {
                    let mut rest = children.iter();
                    let first = rest.next().expect("internal nodes have children");
                    self.stack.push(rest);
                    node = &first.node;
                }
                Node::Leaf(pieces) => {
                    self.leaf = pieces.iter();
                    return;
                }
            }
        }
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = &'a Piece;

    fn next(&mut self) -> Option<&'a Piece> {
        loop {
            if let Some(piece) = self.leaf.next() {
                return Some(piece);
            }
            // The leaf is done: move to the next child of the deepest
            // level that has one. An empty stack means the walk is over.
            let level = self.stack.last_mut()?;
            match level.next() {
                Some(child) => self.descend(&child.node),
                None => {
                    self.stack.pop();
                }
            }
        }
    }
}

/// Lets `Patch::from_edits` and `Patch::invert` read the document
/// directly, in O(log n) per lookup, instead of from a rendered `String`.
impl TextSource for PieceTree {
    fn len(&self) -> usize {
        PieceTree::len(self) // the inherent method, not this one
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        PieceTree::is_char_boundary(self, offset)
    }

    fn slice_into(&self, range: Range<usize>, out: &mut String) {
        let chunks = self.chunks_in(range).expect("callers pass checked ranges");
        out.extend(chunks);
    }
}

impl fmt::Display for PieceTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl Default for PieceTree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
