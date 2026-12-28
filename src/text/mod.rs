//! Text storage over append-only UTF-8 buffers.
//!
//! Two implementations with the same API:
//!
//! - [`PieceTree`]: a B-tree of pieces with byte and line-break metrics,
//!   O(log n) lookups and edits. The one `Document` uses.
//! - [`PieceTable`]: a plain `Vec` of pieces, O(pieces) lookups. Simple
//!   enough to trust, so it is the model the tree is tested against, and
//!   the baseline it is benchmarked against.
//!
//! ```text
//! buffers:  [0] "hello world"          (original, never changes)
//!           [1] ","                    (add buffer of lane 0, only appended to)
//!
//! pieces:   (buf 0, 0..5)              → "hello"
//!           (buf 1, 0..1)              → ","
//!           (buf 0, 5..11)             → " world"
//! ```

mod buffer;
mod piece;
mod position;
mod table;
mod tree;

pub use position::{Bias, Point, PositionError};
pub use table::PieceTable;
pub use tree::{PieceTree, Scanner};
