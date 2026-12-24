//! Replaying real editing sessions (see `benches/traces/README.md`) on
//! each text structure: every keystroke a person made, in order, from
//! an empty document to the finished one. Run with
//! `cargo bench --bench traces`.
//!
//! Unlike the random edits in `text.rs`, real editing is local: long
//! runs of typing at one place, backspaces right after, an occasional
//! jump. These are the traces the published rope benchmarks use.

mod common;

use std::fs::File;
use std::io::BufReader;

use common::{Crop, Doc, Ropey};
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, Criterion, Throughput, criterion_group, criterion_main};
use flate2::read::GzDecoder;
use serde::Deserialize;
use texere::text::{PieceTable, PieceTree};

/// The traces replayed, by file name in `benches/traces`.
const TRACES: [&str; 6] = [
    "automerge-paper",
    "seph-blog1",
    "rustcode",
    "sveltecomponent",
    "friendsforever_flat",
    "clownschool_flat",
];

/// A trace file as stored: only the fields the benchmark needs.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TraceFile {
    end_content: String,
    txns: Vec<Txn>,
}

#[derive(Deserialize)]
struct Txn {
    /// `(position, deleted, inserted)`, counted in code points. The
    /// traces are the ASCII-only variants, so code points are bytes.
    patches: Vec<(usize, usize, String)>,
}

/// One edit of a trace: delete `deleted` bytes at `pos`, then insert
/// `text` there. Every edit deletes or inserts something, or both.
struct Step {
    pos: usize,
    deleted: usize,
    text: String,
}

struct Trace {
    steps: Vec<Step>,
    end_content: String,
}

/// Read `benches/traces/<name>.json.gz`. The patches of a transaction
/// come in descending position order and apply one after another, so
/// the trace flattens into one list of steps.
fn load(name: &str) -> Trace {
    let path = format!("{}/benches/traces/{name}.json.gz", env!("CARGO_MANIFEST_DIR"));
    let file = File::open(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let trace: TraceFile = serde_json::from_reader(BufReader::new(GzDecoder::new(file))).unwrap();
    assert!(trace.end_content.is_ascii(), "{name} is not an ASCII-only trace");
    let steps = trace
        .txns
        .into_iter()
        .flat_map(|txn| txn.patches)
        .map(|(pos, deleted, text)| Step { pos, deleted, text })
        .collect();
    Trace { steps, end_content: trace.end_content }
}

/// Apply every step of `trace` to an empty document.
fn replay<T: Doc>(trace: &Trace) -> T {
    let mut doc = T::from_str("");
    for step in &trace.steps {
        if step.deleted > 0 {
            doc.delete(step.pos..step.pos + step.deleted);
        }
        if !step.text.is_empty() {
            doc.insert(step.pos, &step.text);
        }
    }
    doc
}

fn traces(c: &mut Criterion) {
    for name in TRACES {
        let trace = load(name);
        let mut group = c.benchmark_group(format!("trace/{name}"));
        // Report per edit: one element is one step of the trace.
        group.throughput(Throughput::Elements(trace.steps.len() as u64));
        // A replay takes milliseconds; fewer samples keep the run short.
        group.sample_size(20);
        for_each_doc(&mut group, &trace);
        group.finish();
    }
}

fn for_each_doc(group: &mut BenchmarkGroup<WallTime>, trace: &Trace) {
    replay_on::<PieceTable>(group, trace);
    replay_on::<PieceTree>(group, trace);
    replay_on::<Ropey>(group, trace);
    replay_on::<Crop>(group, trace);
}

fn replay_on<T: Doc>(group: &mut BenchmarkGroup<WallTime>, trace: &Trace) {
    // Once, outside the measurement: the replay must give the recorded
    // final text, or the timing measures something else.
    let mut text = String::new();
    replay::<T>(trace).for_each_chunk(|chunk| text.push_str(chunk));
    assert!(text == trace.end_content, "{} gives the wrong text", T::NAME);

    // Dropping the document is not part of the replay: leave it out.
    group.bench_function(T::NAME, |b| b.iter_with_large_drop(|| replay::<T>(trace)));
}

criterion_group!(benches, traces);
criterion_main!(benches);
