//! Benchmarks of the editor-facing layer: commands through `Document`,
//! with 1 to 1000 cursors.
//!
//! `text.rs` measures the text structures; this measures what the
//! document adds on top: building the patch from the selections, the
//! inverse, mapping the selections, history and grouping, and cursor
//! movement. There is nothing to compare against here, so no `Doc`
//! trait: each benchmark runs one workload on one `Document`.
//!
//! Every workload keeps a steady state, so iterations are alike and
//! memory doesn't grow: typing stays in one undo step, an edit is
//! undone again, a movement goes there and back.

use criterion::measurement::WallTime;
use criterion::{
    AxisScale, BenchmarkGroup, BenchmarkId, Criterion, PlotConfiguration, Throughput,
    criterion_group, criterion_main,
};
use texere::command::{
    collapse, delete, go, insert, is_cursor, Down, End, Left, LineEnd, LineStart, Right, Command, SelectionOp, Start, Step, Up,
};
use texere::change::{Edit, Patch};
use texere::document::Document;
use texere::history::{History, Transaction};
use texere::selection::{Selection, SelectionSet};

const CURSORS: [usize; 4] = [1, 10, 100, 1000];

/// About 1 MiB of text in lines of 61 bytes (60 chars + `\n`), as in
/// `text.rs`: 17 189 lines.
fn text() -> String {
    let line = "the quick brown fox jumps over the lazy dog, again and again\n";
    line.repeat((1 << 20) / line.len())
}

/// A document holding `text()` with `cursors` cursors, spread evenly
/// over the lines, one per line, in column 10: moving up and down never
/// makes two of them meet.
fn document(cursors: usize) -> Document {
    let text = text();
    let line_len = text.find('\n').unwrap() + 1;
    let lines = text.len() / line_len;
    let mut positions = (0..cursors).map(|i| (i * lines / cursors) * line_len + 10);
    let first = Selection::cursor(positions.next().unwrap());
    let mut doc = Document::from_str(&text);
    doc.set_selections(SelectionSet::new(first, positions.map(Selection::cursor)));
    doc
}

/// One group per command, `cursors` as the parameter, reported per
/// cursor (one element is one cursor doing the command once).
fn bench(c: &mut Criterion, name: &str, mut command: impl FnMut(&mut Document)) {
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group(name);
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    for cursors in CURSORS {
        let mut doc = document(cursors);
        group.throughput(Throughput::Elements(cursors as u64));
        group.bench_function(BenchmarkId::from_parameter(cursors), |b| b.iter(|| command(&mut doc)));
    }
    group.finish();
}

/// Typing a word of 8 letters at every cursor, one keystroke at a time,
/// and undoing it: the letters are composed into one undo step, as
/// typing a word is, and one undo takes the word back. Reported per
/// cursor and word.
///
/// (Typing on forever instead would make one ever-growing undo step:
/// each keystroke composes it anew, so the cost would depend on how
/// many iterations ran, see "Grouping cost" in docs/benchmarks.md.)
fn typing(c: &mut Criterion) {
    bench(c, "document_type_word", |doc| {
        for letter in ["w", "o", "r", "d", "w", "o", "r", "d"] {
            doc.insert(letter);
        }
        doc.undo();
    });
}

/// `typing` through the command API: the first letter a new step, the
/// others joined to it (`Step::Join`), as vim joins an insert session.
fn join_word(c: &mut Criterion) {
    let first = insert("w");
    let rest = ["o", "r", "d", "w", "o", "r", "d"].map(|letter| insert(letter).step(Step::Join));
    bench(c, "document_join_word", |doc| {
        doc.run(first);
        for letter in &rest {
            doc.run(letter);
        }
        doc.undo();
    });
}

/// Typing "a" at every cursor and undoing it: a new undo step each
/// time (undo closes the group), with its inverse, dropped again by the
/// next keystroke (it truncates the redo step).
fn type_and_undo(c: &mut Criterion) {
    bench(c, "document_type_undo", |doc| {
        doc.insert("a");
        doc.undo();
    });
}

/// Pasting "a" at every cursor and undoing it: what `document_type_undo`
/// does, always a step of its own. The reference for `run_insert_undo`.
fn paste_and_undo(c: &mut Criterion) {
    bench(c, "document_paste_undo", |doc| {
        doc.paste("a");
        doc.undo();
    });
}

/// `paste_and_undo` through the command API: `run(insert("a"))`.
fn run_insert_and_undo(c: &mut Criterion) {
    bench(c, "document_run_insert_undo", |doc| {
        doc.run(insert("a"));
        doc.undo();
    });
}

/// Backspace at every cursor and undo: `delete_backward`, the reference
/// for `go_backspace_undo`.
fn backspace_and_undo(c: &mut Criterion) {
    bench(c, "document_backspace_undo", |doc| {
        doc.delete_backward();
        doc.undo();
    });
}

/// `backspace_and_undo` from parts: extend each cursor over the char
/// before it, then delete.
fn go_backspace_and_undo(c: &mut Criterion) {
    let backspace = go(Left).extend().when(is_cursor).then(delete());
    bench(c, "document_go_backspace_undo", |doc| {
        doc.run(backspace);
        doc.undo();
    });
}

/// Down and up again: a column lookup and a line lookup per cursor, the
/// goal column kept.
fn up_down(c: &mut Criterion) {
    bench(c, "document_up_down", |doc| {
        doc.move_down(false);
        doc.move_up(false);
    });
}

/// `up_down` through the command API: `go(Down)` and `go(Up)`, the goal
/// column kept the same way.
fn go_up_down(c: &mut Criterion) {
    bench(c, "document_go_up_down", |doc| {
        doc.run(go(Down));
        doc.run(go(Up));
    });
}

/// Right and left again: one char boundary per cursor.
fn left_right(c: &mut Criterion) {
    bench(c, "document_left_right", |doc| {
        doc.move_right(false);
        doc.move_left(false);
    });
}

/// `left_right` through the command API: `go(Right)` and `go(Left)` run
/// by `Document::run`, a scanner per cursor. Its budget: within 10% of
/// `document_left_right` (see "Speed" in docs/design/commands.md).
fn go_left_right(c: &mut Criterion) {
    bench(c, "document_go_left_right", |doc| {
        doc.run(go(Right));
        doc.run(go(Left));
    });
}

/// `left_right` as the CUA arrows built from parts: a cursor moves, a
/// selection collapses. The cursors here are cursors, so this measures
/// the guard on top of the motion.
fn cua_left_right(c: &mut Criterion) {
    let left = go(Left).when(is_cursor).otherwise(collapse(Start));
    let right = go(Right).when(is_cursor).otherwise(collapse(End));
    bench(c, "document_cua_left_right", |doc| {
        doc.run(right);
        doc.run(left);
    });
}

/// Shift+right and Shift+left: the selection grows by a char and
/// shrinks back.
fn shift_left_right(c: &mut Criterion) {
    bench(c, "document_shift_left_right", |doc| {
        doc.move_right(true);
        doc.move_left(true);
    });
}

/// `shift_left_right` through the command API: `.extend()`.
fn go_shift_left_right(c: &mut Criterion) {
    bench(c, "document_go_shift_left_right", |doc| {
        doc.run(go(Right).extend());
        doc.run(go(Left).extend());
    });
}

/// End and Home: the line of every cursor and its range.
fn home_end(c: &mut Criterion) {
    bench(c, "document_home_end", |doc| {
        doc.move_line_end(false);
        doc.move_line_start(false);
    });
}

/// `home_end` through the command API: `go(LineEnd)` and `go(LineStart)`.
fn go_home_end(c: &mut Criterion) {
    bench(c, "document_go_home_end", |doc| {
        doc.run(go(LineEnd));
        doc.run(go(LineStart));
    });
}

/// One undo group of `keys` keystrokes, typed at the end of the text one
/// at a time and joined (`History::record_merged`), then undone (which
/// composes the group once). Reported per keystroke: with groups
/// composed lazily it should stay flat as groups grow.
///
/// History alone, not `Document`, which still closes groups at 100
/// edits. The text is a `String` that only grows at the end, so the
/// text costs nothing and only history is measured.
fn history_group(c: &mut Criterion) {
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group("history_group");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    for keys in [100, 1000, 10_000, 100_000] {
        group.throughput(Throughput::Elements(keys as u64));
        group.bench_function(BenchmarkId::from_parameter(keys), |b| {
            let mut history = History::new();
            b.iter(|| {
                let mut text = String::new();
                for i in 0..keys {
                    let t = keystroke(&text, i);
                    text.push('a');
                    if i == 0 { history.record(t) } else { history.record_merged(t); }
                }
                history.undo().unwrap();
            });
        });
    }
    group.finish();
}

/// `history_group` as history used to do it: each keystroke composed
/// into the step at once (`Transaction::merge`), copying the whole step:
/// quadratic in the group (10 samples, the longest takes seconds).
fn history_group_eager(c: &mut Criterion) {
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group("history_group_eager");
    group.sample_size(10);
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    for keys in [100, 1000, 10_000, 100_000] {
        group.throughput(Throughput::Elements(keys as u64));
        group.bench_function(BenchmarkId::from_parameter(keys), |b| {
            b.iter(|| {
                let mut text = String::new();
                let mut step: Option<Transaction> = None;
                for i in 0..keys {
                    let t = keystroke(&text, i);
                    text.push('a');
                    step = Some(match step { Some(s) => s.merge(&t).unwrap(), None => t });
                }
                step
            });
        });
    }
    group.finish();
}

/// Typing "a" at the end of `text`, the `i`th key: the cursor at `i`.
fn keystroke(text: &String, i: usize) -> Transaction {
    let patch = Patch::from_edits(text, [Edit::new(i..i, "a")]).unwrap();
    let cursor = |at| SelectionSet::single(Selection::cursor(at));
    Transaction::new(text, patch, cursor(i), cursor(i + 1)).unwrap()
}

criterion_group!(benches, typing, join_word, type_and_undo, paste_and_undo, run_insert_and_undo, backspace_and_undo, go_backspace_and_undo, up_down, go_up_down, left_right, go_left_right, cua_left_right, shift_left_right, go_shift_left_right, home_end, go_home_end, history_group, history_group_eager);
criterion_main!(benches);
