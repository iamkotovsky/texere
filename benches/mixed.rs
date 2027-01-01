//! The commands of `document.rs` in a program that also runs them in
//! another way: through `&dyn Command`, as a keymap would. (Until ADR
//! 23 it also ran them on a single tracked range, a second kind of
//! target.) Compared with `document.rs`, where each
//! command has one use, this shows whether a command's speed depends on
//! the rest of the program: the compiler inlines a function with one
//! caller more readily than one with several.
//!
//! The `mixed_<command>` groups match `document_<command>` of
//! `document.rs`, the same workload on a tracked set of 1 to 1000
//! cursors: they should agree within noise. `mixed_dyn_<command>` is the
//! other use, measured too.

use criterion::measurement::WallTime;
use criterion::{criterion_group, criterion_main, BenchmarkGroup, BenchmarkId, Criterion, Throughput};
use texere::command::{
    collapse, delete, go, insert, is_cursor, Command, Down, End, Left, Right, SelectionOp, Start, Up,
};
use texere::document::{Document, Selection};
use texere::selection::{Region, Regions};

const CURSORS: [usize; 4] = [1, 10, 100, 1000];

/// As in `document.rs`: about 1 MiB in lines of 61 bytes.
fn text() -> String {
    let line = "the quick brown fox jumps over the lazy dog, again and again\n";
    line.repeat((1 << 20) / line.len())
}

/// As in `document.rs`: `cursors` cursors, one per line, in column 10.
fn set(text: &str, cursors: usize) -> Regions {
    let line_len = text.find('\n').unwrap() + 1;
    let lines = text.len() / line_len;
    let mut positions = (0..cursors).map(|i| (i * lines / cursors) * line_len + 10);
    let first = Region::cursor(positions.next().unwrap());
    Regions::from_regions(first, positions.map(Region::cursor))
}

/// A workload: its name, two commands, and whether the second step is
/// an undo instead of the second command.
type Workload = (&'static str, Box<dyn Command>, Box<dyn Command>, bool);

/// The commands, each a pair run one after the other, with an undo
/// after an edit, so every iteration starts where the last one did.
fn workloads() -> Vec<Workload> {
    let backspace = go(Left).extend().when(is_cursor).then(delete());
    let left = go(Left).when(is_cursor).otherwise(collapse(Start));
    let right = go(Right).when(is_cursor).otherwise(collapse(End));
    vec![
        ("go_left_right", Box::new(go(Right)), Box::new(go(Left)), false),
        ("cua_left_right", Box::new(right), Box::new(left), false),
        ("go_up_down", Box::new(go(Down)), Box::new(go(Up)), false),
        ("run_insert_undo", Box::new(insert("a")), Box::new(insert("a")), true),
        ("go_backspace_undo", Box::new(backspace), Box::new(backspace), true),
    ]
}

/// A pair of commands on `target`, statically: `a`, then `b` or an undo.
fn pair(doc: &mut Document, target: &mut Selection, a: impl Command, b: impl Command, undo: bool) {
    doc.run(target, a).unwrap();
    if undo {
        doc.undo(target).unwrap();
    } else {
        doc.run(target, b).unwrap();
    }
}

/// One group of `name` over 1 to 1000 cursors on a tracked set.
fn sets(c: &mut Criterion, name: &str, mut iteration: impl FnMut(&mut Document, &mut Selection)) {
    let text = text();
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group(name);
    for cursors in CURSORS {
        let mut doc = Document::from_str(&text);
        let mut view = doc.selection(set(&text, cursors)).unwrap();
        group.throughput(Throughput::Elements(cursors as u64));
        group.bench_function(BenchmarkId::from_parameter(cursors), |b| b.iter(|| iteration(&mut doc, &mut view)));
    }
    group.finish();
}

/// The commands as `document.rs` runs them: statically, on a set.
fn static_sets(c: &mut Criterion) {
    let backspace = go(Left).extend().when(is_cursor).then(delete());
    let left = go(Left).when(is_cursor).otherwise(collapse(Start));
    let right = go(Right).when(is_cursor).otherwise(collapse(End));
    sets(c, "mixed_go_left_right", |doc, view| pair(doc, view, go(Right), go(Left), false));
    sets(c, "mixed_cua_left_right", |doc, view| pair(doc, view, right, left, false));
    sets(c, "mixed_go_up_down", |doc, view| pair(doc, view, go(Down), go(Up), false));
    sets(c, "mixed_run_insert_undo", |doc, view| pair(doc, view, insert("a"), insert("a"), true));
    sets(c, "mixed_go_backspace_undo", |doc, view| pair(doc, view, backspace, backspace, true));
}

/// The same commands as a keymap holds them: `&dyn Command`, on a set.
fn dyn_sets(c: &mut Criterion) {
    for (name, a, b, undo) in workloads() {
        sets(c, &format!("mixed_dyn_{name}"), |doc, view| pair(doc, view, &*a, &*b, undo));
    }
}


criterion_group!(benches, static_sets, dyn_sets);
criterion_main!(benches);
