//! Benchmarks for the text types, next to other text structures as
//! baselines (ropey, crop). Run with `cargo bench --bench text`.
//!
//! Every workload is written once, generic over `common::Doc`, and runs
//! for each structure: IDs like `insert/tree/1000`, `insert/crop/1000`.

mod common;

use std::hint::black_box;

use common::{Crop, Doc, Ropey};
use criterion::measurement::WallTime;
use criterion::{
    AxisScale, BenchmarkGroup, BenchmarkId, Criterion, PlotConfiguration, Throughput,
    criterion_group, criterion_main,
};
use texere::change::{Assoc, Edit, Patch};
use texere::text::{PieceTable, PieceTree};

/// Run `$bench::<T>(args…)` for every structure compared.
macro_rules! for_each_doc {
    ($bench:ident($($arg:expr),* $(,)?)) => {
        $bench::<PieceTable>($($arg),*);
        $bench::<PieceTree>($($arg),*);
        $bench::<Ropey>($($arg),*);
        $bench::<Crop>($($arg),*);
    };
}

/// About `bytes` bytes of text, in lines of 61 bytes (60 chars + `\n`).
fn document(bytes: usize) -> String {
    let line = "the quick brown fox jumps over the lazy dog, again and again\n";
    line.repeat(bytes / line.len())
}

/// A tiny random number generator (xorshift64). Benchmarks need
/// inputs that look random but are the same on every run, so that two
/// runs, and every structure, measure the same document.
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
/// In a piece table or tree each insert usually splits a piece, adding
/// two, so the edited document has about `2 * count` pieces. (A rope
/// copies the text into its leaves and doesn't fragment.) The document
/// is ASCII, so every offset is a char boundary.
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

/// The 1 MiB document after `edits` scattered inserts: the same text in
/// every structure.
fn fragmented<T: Doc>(edits: usize) -> T {
    let text = document(1 << 20);
    let mut doc = T::from_str(&text);
    for (offset, word) in scattered_edits(edits, text.len()) {
        doc.insert(offset, word);
    }
    doc
}

/// The sizes of the edited documents: 100 to 100 000 scattered edits
/// (about 200 to 200 000 pieces in a piece table or tree).
const EDITS: [usize; 4] = [100, 1_000, 10_000, 100_000];

/// The cursor counts of the multi-cursor benchmarks.
const CURSORS: [usize; 4] = [1, 10, 100, 1_000];

/// A group whose parameter grows 10× at a time: draw its summary chart
/// on a log scale, where each size gets the same room.
fn log_scale_group<'a>(c: &'a mut Criterion, name: &str) -> BenchmarkGroup<'a, WallTime> {
    let mut group = c.benchmark_group(name);
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    group
}

/// Loading a document: copy the text in and record where the lines are.
fn from_str(c: &mut Criterion) {
    // Prepared once, outside the measurement.
    let text = document(1 << 20); // 1 MiB

    let mut group = c.benchmark_group("from_str");
    // Report bytes per second, not only time per run.
    group.throughput(Throughput::Bytes(text.len() as u64));

    // A reference point: only copying the text, the least any load does.
    group.bench_function("copy only", |b| b.iter(|| black_box(&text).to_owned()));
    for_each_doc!(from_str_of(&mut group, &text));
    group.finish();
}

fn from_str_of<T: Doc>(group: &mut BenchmarkGroup<WallTime>, text: &str) {
    group.bench_function(T::NAME, |b| b.iter(|| T::from_str(black_box(text))));
}

/// Inserting a byte at each of 100 random offsets, for documents edited
/// 100 to 100 000 times.
///
/// Each insert is deleted again right away, so the document stays the
/// same however many iterations criterion runs. In a piece tree only the
/// first pass splits pieces (about 100 more); after it, each byte goes
/// in at a boundary an earlier split left behind.
fn insert(c: &mut Criterion) {
    const PLACES: usize = 100;
    let mut group = log_scale_group(c, "insert");
    // One iteration does 100 insert + delete pairs.
    group.throughput(Throughput::Elements(PLACES as u64));

    for edits in EDITS {
        let offsets = random_offsets(PLACES, document(1 << 20).len() + 5 * edits);
        for_each_doc!(insert_into(&mut group, edits, &offsets));
    }
    group.finish();
}

fn insert_into<T: Doc>(group: &mut BenchmarkGroup<WallTime>, edits: usize, offsets: &[usize]) {
    let mut doc = fragmented::<T>(edits);
    group.bench_function(BenchmarkId::new(T::NAME, edits), |b| {
        b.iter(|| {
            for &offset in offsets {
                doc.insert(black_box(offset), "x");
                doc.delete(offset..offset + 1);
            }
        })
    });
}

/// Finding the line and column of 100 random offsets: the search alone,
/// without changing anything. Compare it with `insert`, which
/// searches and then changes the structure.
fn offset_to_point(c: &mut Criterion) {
    const QUERIES: usize = 100;
    let mut group = log_scale_group(c, "offset_to_point");
    // One iteration does 100 queries; also report queries per second.
    group.throughput(Throughput::Elements(QUERIES as u64));

    for edits in EDITS {
        let offsets = random_offsets(QUERIES, document(1 << 20).len() + 5 * edits);
        for_each_doc!(points_in(&mut group, edits, &offsets));
    }
    group.finish();
}

fn points_in<T: Doc>(group: &mut BenchmarkGroup<WallTime>, edits: usize, offsets: &[usize]) {
    let doc = fragmented::<T>(edits);
    group.bench_function(BenchmarkId::new(T::NAME, edits), |b| {
        b.iter(|| {
            for &offset in offsets {
                black_box(doc.point(black_box(offset)));
            }
        })
    });
}

/// One keystroke and its backspace with 1 to 1000 cursors, in a document
/// edited 10 000 times.
///
/// Each iteration types "a" at every cursor as one `Patch`, then
/// deletes those bytes again as a second one, the way an editor handles
/// two keystrokes. Building the patches is timed too: it reads the
/// document (`TextSource`) to check every edit. The backspace leaves the
/// document as it was, so every iteration sees the same document.
fn multi_cursor(c: &mut Criterion) {
    let mut group = log_scale_group(c, "multi_cursor");
    for cursors in CURSORS {
        let positions = cursor_positions(cursors);
        // Report per cursor: one element is one cursor typing and
        // deleting a character.
        group.throughput(Throughput::Elements(positions.len() as u64));
        for_each_doc!(type_and_delete(&mut group, cursors, &positions));
    }
    group.finish();
}

fn type_and_delete<T: Doc>(group: &mut BenchmarkGroup<WallTime>, cursors: usize, positions: &[usize]) {
    let mut doc = fragmented::<T>(10_000);
    group.bench_function(BenchmarkId::new(T::NAME, cursors), |b| {
        b.iter(|| {
            let typing = Patch::from_edits(&doc, type_at(positions)).unwrap();
            doc.apply(&typing);
            let backspace = Patch::from_edits(&doc, backspace_at(positions)).unwrap();
            doc.apply(&backspace);
        })
    });
}

/// Continuous typing with 1 to 1000 cursors, in a document edited
/// 10 000 times: each iteration types "a" at every cursor, and the
/// cursors move past what they typed.
///
/// Unlike `multi_cursor` there is no backspace. In a piece tree each
/// cursor appends to its own lane, so after the first keystroke every
/// "a" extends the cursor's piece instead of adding one. The pieces and
/// the tree's shape stay the same while the document grows, so
/// iterations are alike.
fn typing(c: &mut Criterion) {
    let mut group = log_scale_group(c, "typing");
    for cursors in CURSORS {
        let positions = cursor_positions(cursors);
        group.throughput(Throughput::Elements(positions.len() as u64));
        for_each_doc!(keep_typing(&mut group, cursors, &positions));
    }
    group.finish();
}

fn keep_typing<T: Doc>(group: &mut BenchmarkGroup<WallTime>, cursors: usize, start: &[usize]) {
    // A fresh document for every structure and count: typing makes it grow.
    let mut doc = fragmented::<T>(10_000);
    let mut positions = start.to_vec();
    group.bench_function(BenchmarkId::new(T::NAME, cursors), |b| {
        b.iter(|| {
            let patch = Patch::from_edits(&doc, type_at(&positions)).unwrap();
            doc.apply(&patch);
            move_cursors(&patch, &mut positions);
        })
    });
}

/// Reading the whole document chunk by chunk, as saving or searching
/// does, for documents edited 100 to 100 000 times.
///
/// The work per chunk is nothing (`black_box` only hands it over), so
/// this measures what it costs to walk from one chunk to the next. A
/// piece tree has a chunk per piece, a rope a chunk per leaf (about
/// 1 KB), however much the document was edited.
fn read_all(c: &mut Criterion) {
    let mut group = log_scale_group(c, "read_all");
    for edits in EDITS {
        // Bytes per second: the structures cut the text into different
        // numbers of chunks, but all hold the same text.
        group.throughput(Throughput::Bytes((document(1 << 20).len() + 5 * edits) as u64));
        for_each_doc!(read(&mut group, edits));
        read_compacted(&mut group, edits);
    }
    group.finish();
}

fn read<T: Doc>(group: &mut BenchmarkGroup<WallTime>, edits: usize) {
    let doc = fragmented::<T>(edits);
    group.bench_function(BenchmarkId::new(T::NAME, edits), |b| {
        b.iter(|| {
            doc.for_each_chunk(|chunk| {
                black_box(chunk);
            })
        })
    });
}

/// `read` for the tree after `compact()`: the same text as one piece, as
/// if just loaded. What compacting buys for reading.
fn read_compacted(group: &mut BenchmarkGroup<WallTime>, edits: usize) {
    let mut tree = fragmented::<PieceTree>(edits);
    tree.compact();
    group.bench_function(BenchmarkId::new("tree compacted", edits), |b| {
        b.iter(|| {
            tree.for_each_chunk(|chunk| {
                black_box(chunk);
            })
        })
    });
}

/// The document sizes for the scanner: as loaded (0 edits, one piece),
/// lightly and heavily edited.
const SCAN_EDITS: [usize; 3] = [0, 1_000, 100_000];

/// Reading every char of the document, the tree's `Scanner` against the
/// ways to read chars without one: `str::chars` on the whole text (the
/// floor) and `chars` on each chunk (forward only, how reading worked
/// before the scanner). The same cheap fold over every char in each, so
/// the chars can't be optimized away. The text is ASCII: decoding takes
/// its one-byte path, so this is mostly the cost of the walk.
fn scan_chars(c: &mut Criterion) {
    let mut group = c.benchmark_group("scan_chars");
    for edits in SCAN_EDITS {
        let tree = fragmented::<PieceTree>(edits);
        let text = tree.to_string();
        group.throughput(Throughput::Bytes(text.len() as u64));
        group.bench_function(BenchmarkId::new("str chars", edits), |b| {
            b.iter(|| fold(black_box(&text).chars()))
        });
        group.bench_function(BenchmarkId::new("chunks chars", edits), |b| {
            b.iter(|| fold(black_box(&tree).chunks().flat_map(str::chars)))
        });
        group.bench_function(BenchmarkId::new("scanner forward", edits), |b| {
            b.iter(|| fold(black_box(&tree).scanner(0).unwrap()))
        });
        group.bench_function(BenchmarkId::new("scanner backward", edits), |b| {
            b.iter(|| {
                let mut scanner = black_box(&tree).scanner(tree.len()).unwrap();
                fold(std::iter::from_fn(|| scanner.prev()))
            })
        });
    }
    group.finish();
}

/// A cheap use of every char: a wrapping sum of their code points.
fn fold(chars: impl Iterator<Item = char>) -> u32 {
    chars.fold(0, |sum, c| sum.wrapping_add(c as u32))
}

/// Making a scanner at 100 random offsets and reading one char there:
/// what every motion pays per selection before it reads anything.
fn scanner_seek(c: &mut Criterion) {
    let mut group = log_scale_group(c, "scanner_seek");
    for edits in EDITS {
        let tree = fragmented::<PieceTree>(edits);
        let offsets = random_offsets(100, tree.len());
        group.throughput(Throughput::Elements(offsets.len() as u64));
        group.bench_function(BenchmarkId::new("tree", edits), |b| {
            b.iter(|| {
                for &offset in &offsets {
                    black_box(tree.scanner(black_box(offset)).unwrap().peek());
                }
            })
        });
    }
    group.finish();
}

/// `cursors` sorted, distinct cursor positions in the 10 000-edit
/// document. Edits must come in document order, without duplicates.
fn cursor_positions(cursors: usize) -> Vec<usize> {
    let mut positions = random_offsets(cursors, document(1 << 20).len() + 5 * 10_000);
    positions.sort_unstable();
    positions.dedup();
    positions
}

/// Move every cursor through `patch`: past text typed at it. One walk
/// over the changes for all cursors, which works because they are sorted.
fn move_cursors(patch: &Patch, positions: &mut [usize]) {
    patch.map_positions(positions, Assoc::After).unwrap();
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

/// Not a benchmark: check that every structure ends up with the same
/// text and the same line numbers after the same edits, so that the
/// comparisons compare the same work.
fn structures_agree(_: &mut Criterion) {
    fn text_of<T: Doc>(doc: &T) -> String {
        let mut text = String::new();
        doc.for_each_chunk(|chunk| text.push_str(chunk));
        text
    }
    fn edited<T: Doc>() -> (String, Vec<(usize, usize)>) {
        let mut doc = fragmented::<T>(1_000);
        let mut positions = random_offsets(100, doc.len());
        positions.sort_unstable();
        positions.dedup();
        for _ in 0..3 {
            let patch = Patch::from_edits(&doc, type_at(&positions)).unwrap();
            doc.apply(&patch);
            move_cursors(&patch, &mut positions);
        }
        let points = random_offsets(100, doc.len()).into_iter().map(|o| doc.point(o)).collect();
        (text_of(&doc), points)
    }
    let expected = edited::<PieceTree>();
    assert!(edited::<PieceTable>() == expected, "table differs from tree");
    assert!(edited::<Ropey>() == expected, "ropey differs from tree");
    assert!(edited::<Crop>() == expected, "crop differs from tree");
}

criterion_group!(
    benches,
    structures_agree,
    from_str,
    insert,
    offset_to_point,
    multi_cursor,
    typing,
    read_all,
    scan_chars,
    scanner_seek
);
criterion_main!(benches);
