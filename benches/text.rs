//! Benchmarks for the text types. Run with `cargo bench`.

use std::hint::black_box;

use criterion::{
    AxisScale, BenchmarkId, Criterion, PlotConfiguration, Throughput, criterion_group,
    criterion_main,
};
use texere::change::{Assoc, Changes, Edit};
use texere::text::{PieceTable, PieceTree};

/// About `bytes` bytes of text, in lines of 61 bytes (60 chars + `\n`).
fn document(bytes: usize) -> String {
    let line = "the quick brown fox jumps over the lazy dog, again and again\n";
    line.repeat(bytes / line.len())
}

/// Loading a document: copy the text into the original buffer and
/// record where every `\n` is.
fn from_str(c: &mut Criterion) {
    // Prepared once, outside the measurement.
    let text = document(1 << 20); // 1 MiB

    let mut group = c.benchmark_group("from_str");
    // Report bytes per second, not only time per run.
    group.throughput(Throughput::Bytes(text.len() as u64));

    // A reference point: only copying the text, the least any load does.
    group.bench_function("copy only", |b| b.iter(|| black_box(&text).to_owned()));
    group.bench_function("table", |b| b.iter(|| PieceTable::from_str(black_box(&text))));
    group.bench_function("tree", |b| b.iter(|| PieceTree::from_str(black_box(&text))));

    group.finish();
}

/// A tiny random number generator (xorshift64). Benchmarks need
/// inputs that look random but are the same on every run, so that two
/// runs, and the table and the tree, measure the same document.
struct Rng(u64);

impl Rng {
    /// A generator that always produces the same numbers for `seed`.
    fn new(seed: u64) -> Self {
        // xorshift gets stuck at 0, so never start there.
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number in `0..n`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// `count` inserts of a short word at random places in a document of
/// `len` bytes, as `(offset, text)` in the order to apply them.
///
/// Each insert usually lands inside a piece and splits it, adding two
/// pieces, so the edited document has about `2 * count` pieces. The
/// document is ASCII, so every offset is a char boundary.
fn scattered_edits(count: usize, len: usize) -> Vec<(usize, &'static str)> {
    let mut rng = Rng::new(42);
    let mut len = len;
    let mut edits = Vec::with_capacity(count);
    for _ in 0..count {
        let word = "edit ";
        edits.push((rng.below(len + 1), word));
        len += word.len();
    }
    edits
}

/// `count` random offsets in a document of `len` bytes, always the same
/// ones. Querying many places averages over the paths through the tree
/// and the pieces the offsets land in, where a single place is a sample
/// of one.
fn random_offsets(count: usize, len: usize) -> Vec<usize> {
    let mut rng = Rng::new(7);
    (0..count).map(|_| rng.below(len + 1)).collect()
}

/// The 1 MiB document after `edits` scattered inserts, as a table and
/// a tree with the same pieces.
fn fragmented(edits: usize) -> (PieceTable, PieceTree) {
    let text = document(1 << 20);
    let mut table = PieceTable::from_str(&text);
    let mut tree = PieceTree::from_str(&text);
    for (offset, word) in scattered_edits(edits, text.len()) {
        table.insert(offset, word).unwrap();
        tree.insert(offset, word).unwrap();
    }
    (table, tree)
}

/// Inserting a byte at each of 100 random offsets, for documents edited
/// 100 to 100 000 times (about 200 to 200 000 pieces).
///
/// Each insert is deleted again right away, so the document stays the
/// same however many iterations criterion runs. Only the first pass
/// splits pieces (about 100 more); after it, each byte goes in at a
/// boundary an earlier split left behind.
fn insert(c: &mut Criterion) {
    const PLACES: usize = 100;
    let mut group = c.benchmark_group("insert");
    // The sizes grow 10× at a time, so draw the summary chart on a
    // log scale, where each size gets the same room.
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    // One iteration does 100 insert + delete pairs.
    group.throughput(Throughput::Elements(PLACES as u64));

    for edits in [100, 1_000, 10_000, 100_000] {
        let (mut table, mut tree) = fragmented(edits);
        let offsets = random_offsets(PLACES, table.len());

        // "table/1000", "tree/1000"...: one line per type, one point
        // per size.
        group.bench_function(BenchmarkId::new("table", edits), |b| {
            b.iter(|| {
                for &offset in &offsets {
                    table.insert(black_box(offset), "x").unwrap();
                    table.delete(offset..offset + 1).unwrap();
                }
            })
        });
        group.bench_function(BenchmarkId::new("tree", edits), |b| {
            b.iter(|| {
                for &offset in &offsets {
                    tree.insert(black_box(offset), "x").unwrap();
                    tree.delete(offset..offset + 1).unwrap();
                }
            })
        });
    }
    group.finish();
}

/// Finding the line and column of 100 random offsets: the search alone,
/// without changing anything. Compare it with `insert`, which
/// searches and then changes the structure.
fn offset_to_point(c: &mut Criterion) {
    const QUERIES: usize = 100;
    let mut group = c.benchmark_group("offset_to_point");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    // One iteration does 100 queries; also report queries per second.
    group.throughput(Throughput::Elements(QUERIES as u64));

    for edits in [100, 1_000, 10_000, 100_000] {
        let (table, tree) = fragmented(edits);
        let offsets = random_offsets(QUERIES, table.len());

        group.bench_function(BenchmarkId::new("table", edits), |b| {
            b.iter(|| {
                for &offset in &offsets {
                    black_box(table.offset_to_point(black_box(offset)).unwrap());
                }
            })
        });
        group.bench_function(BenchmarkId::new("tree", edits), |b| {
            b.iter(|| {
                for &offset in &offsets {
                    black_box(tree.offset_to_point(black_box(offset)).unwrap());
                }
            })
        });
    }
    group.finish();
}

/// One keystroke and its backspace with 1 to 1000 cursors, in a document
/// edited 10 000 times (about 20 000 pieces).
///
/// Each iteration types "a" at every cursor as one `Changes`, then
/// deletes those bytes again as a second one, the way an editor handles
/// two keystrokes. Building the changes is timed too: it reads the
/// document (`TextSource`) to check every edit. The backspace leaves the
/// document as it was, so every iteration sees the same document.
fn multi_cursor(c: &mut Criterion) {
    let mut group = c.benchmark_group("multi_cursor");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));

    let (mut table, mut tree) = fragmented(10_000);
    for cursors in [1, 10, 100, 1_000] {
        // Edits must come in document order, without duplicates.
        let mut positions = random_offsets(cursors, table.len());
        positions.sort_unstable();
        positions.dedup();
        // Report per cursor: one element is one cursor typing and
        // deleting a character.
        group.throughput(Throughput::Elements(positions.len() as u64));

        group.bench_function(BenchmarkId::new("table", cursors), |b| {
            b.iter(|| {
                let typing = Changes::from_edits(&table, type_at(&positions)).unwrap();
                table.apply(&typing).unwrap();
                let backspace = Changes::from_edits(&table, backspace_at(&positions)).unwrap();
                table.apply(&backspace).unwrap();
            })
        });
        group.bench_function(BenchmarkId::new("tree", cursors), |b| {
            b.iter(|| {
                let typing = Changes::from_edits(&tree, type_at(&positions)).unwrap();
                tree.apply(&typing).unwrap();
                let backspace = Changes::from_edits(&tree, backspace_at(&positions)).unwrap();
                tree.apply(&backspace).unwrap();
            })
        });
    }
    group.finish();
}

/// Reading the whole document piece by piece with `chunks()`, as saving
/// or searching does, for documents edited 100 to 100 000 times.
///
/// The work per chunk is nothing (`black_box` only hands it over), so
/// this measures what it costs to walk from one piece to the next.
fn read_all(c: &mut Criterion) {
    let mut group = c.benchmark_group("read_all");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));

    for edits in [100, 1_000, 10_000, 100_000] {
        let (table, tree) = fragmented(edits);
        // Report per piece: one element is one chunk handed out.
        let pieces = table.chunks().count();
        group.throughput(Throughput::Elements(pieces as u64));

        group.bench_function(BenchmarkId::new("table", edits), |b| {
            b.iter(|| {
                for chunk in table.chunks() {
                    black_box(chunk);
                }
            })
        });
        group.bench_function(BenchmarkId::new("tree", edits), |b| {
            b.iter(|| {
                for chunk in tree.chunks() {
                    black_box(chunk);
                }
            })
        });
    }
    group.finish();
}

/// Continuous typing with 1 to 1000 cursors, in a document edited
/// 10 000 times (about 20 000 pieces): each iteration types "a" at every
/// cursor, and the cursors move past what they typed.
///
/// Unlike `multi_cursor` there is no backspace. Each cursor appends to
/// its own lane, so after the first keystroke every "a" extends the
/// cursor's piece instead of adding one. The pieces and the tree's shape
/// stay the same while the document grows, so iterations are alike.
fn typing(c: &mut Criterion) {
    let mut group = c.benchmark_group("typing");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));

    for cursors in [1, 10, 100, 1_000] {
        // A fresh document for every count: typing makes it grow.
        let (mut table, mut tree) = fragmented(10_000);
        let mut start = random_offsets(cursors, table.len());
        start.sort_unstable();
        start.dedup();
        group.throughput(Throughput::Elements(start.len() as u64));

        let mut positions = start.clone();
        group.bench_function(BenchmarkId::new("table", cursors), |b| {
            b.iter(|| {
                let changes = Changes::from_edits(&table, type_at(&positions)).unwrap();
                table.apply(&changes).unwrap();
                move_cursors(&changes, &mut positions);
            })
        });
        let mut positions = start;
        group.bench_function(BenchmarkId::new("tree", cursors), |b| {
            b.iter(|| {
                let changes = Changes::from_edits(&tree, type_at(&positions)).unwrap();
                tree.apply(&changes).unwrap();
                move_cursors(&changes, &mut positions);
            })
        });
    }
    group.finish();
}

/// Move every cursor through `changes`: past text typed at it. One walk
/// over the changes for all cursors, which works because they are sorted.
fn move_cursors(changes: &Changes, positions: &mut [usize]) {
    changes.map_positions(positions, Assoc::After).unwrap();
}

/// Type "a" at every position (sorted, in the current document).
fn type_at(positions: &[usize]) -> impl Iterator<Item = Edit<'static>> + '_ {
    positions.iter().map(|&p| Edit::new(p..p, "a"))
}

/// Delete the "a" that `type_at(positions)` typed before each position.
/// The k-th "a" sits at `p + k`: the k earlier inserts moved it.
fn backspace_at(positions: &[usize]) -> impl Iterator<Item = Edit<'static>> + '_ {
    positions
        .iter()
        .enumerate()
        .map(|(k, &p)| Edit::new(p + k..p + k + 1, ""))
}

criterion_group!(benches, from_str, insert, offset_to_point, multi_cursor, typing, read_all);
criterion_main!(benches);
