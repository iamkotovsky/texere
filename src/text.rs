//! Text storage over append-only UTF-8 buffers: [`PieceTree`], a B-tree
//! of pieces with byte and line-break metrics, O(log n) lookups and
//! edits.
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
mod tree;

pub use position::{Bias, Point, Position, PositionError, Unit};
pub use tree::{PieceTree, Scanner};
