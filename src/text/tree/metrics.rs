//! The summary every tree node keeps about the text below it.

use std::iter::Sum;
use std::ops::{Add, AddAssign, Sub, SubAssign};

/// How much text a piece, leaf or subtree holds: its length in bytes
/// and the number of `\n` in it.
///
/// Internal nodes store one `Metrics` per child. Seeking a byte offset
/// or a line subtracts whole children's metrics instead of visiting
/// them, which is what makes lookups O(log n).
///
/// Metrics add up: the metrics of two texts placed one after the other
/// are the sum of their metrics. (`line_breaks` counts `\n`, not lines,
/// so that this holds: "a\n" + "b" has 1 break, and so does "a\nb".)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Metrics {
    pub(super) bytes: usize,
    pub(super) line_breaks: usize,
}

impl Add for Metrics {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            line_breaks: self.line_breaks + other.line_breaks,
        }
    }
}

impl AddAssign for Metrics {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

/// `a - b` where `b` is a part of `a`: what is left of a node after a
/// part of it splits off. Panics (in debug builds) if `b` is bigger.
impl Sub for Metrics {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            bytes: self.bytes - other.bytes,
            line_breaks: self.line_breaks - other.line_breaks,
        }
    }
}

impl SubAssign for Metrics {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

/// Lets a node total its children with `.sum()`.
impl Sum for Metrics {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), Add::add)
    }
}
