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

use metrics::Metrics;
