//! Text storage over append-only UTF-8 buffers.
//!
//! For now a piece *table*: a `Vec` of pieces. Later a piece *tree*
//! with byte and line-break metrics for O(log n) lookups, behind the
//! same API.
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
