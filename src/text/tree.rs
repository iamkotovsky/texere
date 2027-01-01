//! A piece *tree*: a B-tree whose leaves hold pieces in document order.
//!
//! Instead of keys, every internal node stores the [`Metrics`] (bytes,
//! line breaks) of each child, so finding an offset or a line skips
//! whole subtrees: O(log n) instead of a list's O(pieces).
//!
//! ```text
//!                 [ (16 bytes, 1 break) | (10 bytes, 2 breaks) ]
//!                       /                        \
//!   [ "Hello " "world\n" "fo" ]        [ "o\nbar" "\n" "baz" ]
//! ```

mod boundaries;
mod columns;
mod edit;
#[cfg(test)]
mod invariants;
mod lines;
mod metrics;
mod node;
mod read;
mod scanner;

pub use scanner::Scanner;

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use super::buffer::{Buffer, BufferId};
use super::piece::Piece;
use crate::change::TextSource;
use metrics::Metrics;
use node::{piece_metrics, Entries, Node};

/// A document as a B-tree of pieces.
///
/// Buffer 0 holds the original text, the others are append-only add
/// buffers.
pub struct PieceTree {
    buffers: Vec<Buffer>,
    root: Arc<Node>,
    /// The root's metrics: the whole document's. The root has no parent
    /// `Child` to keep them in, so the tree keeps them.
    metrics: Metrics,
    /// Add buffers, one per lane: lane k is the buffer for the k-th
    /// insert of a `Patch`, so each cursor's typing stays contiguous.
    /// Created on demand; a plain `insert` uses lane 0.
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

    /// Is the document empty? O(1).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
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

/// A summary, not the text: a document can be megabytes, and `{:?}`
/// output ends up in logs. `Display` (or `chunks`) gives the text.
///
/// ```text
/// PieceTree { len: 12, lines: 2, pieces: 3, buffers: 2 }
/// ```
impl fmt::Debug for PieceTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PieceTree")
            .field("len", &self.len())
            .field("lines", &self.line_count())
            .field("pieces", &self.pieces().count())
            .field("buffers", &self.buffers.len())
            .finish()
    }
}

impl Default for PieceTree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
