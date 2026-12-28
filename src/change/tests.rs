//! Tests for `Patch`.

use std::ops::Range;

use super::*;
use Assoc::{After, Before};
use Operation::*;

mod basics;
mod compose;
mod edit;
mod invert;
mod map;
mod props;
mod source;

/// The operations of `patch`, collected to compare them.
fn ops(patch: &Patch) -> Vec<Operation<'_>> {
    patch.ops().collect()
}

/// `map_positions` on a copy of `positions`.
fn mapped(patch: &Patch, positions: &[usize], assoc: Assoc) -> Option<Vec<usize>> {
    let mut positions = positions.to_vec();
    patch.map_positions(&mut positions, assoc)?;
    Some(positions)
}
