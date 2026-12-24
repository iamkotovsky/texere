//! Benchmarks for the text types. Run with `cargo bench`.

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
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

criterion_group!(benches, from_str);
criterion_main!(benches);
