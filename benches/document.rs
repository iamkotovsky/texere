//! Benchmarks of the editor-facing layer: commands through `Document`,
//! with 1 to 1000 cursors.
//!
//! `text.rs` measures the text structures; this measures what the
//! document adds on top: building the patch from the selections, the
//! inverse, mapping the selections, history, and cursor movement. The
//! numbers of the hand-written commands these were measured against
//! (removed) are in docs/benchmarks.md. There is nothing to compare against here, so no `Doc`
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
    collapse, delete, edit_with, go, insert, is_cursor, Site, Down, End, Left, LineEnd, LineStart, Right, Command, SelectionOp, Start, Step, Up,
};
use texere::change::{Edit, Patch};
use texere::document::{Document, Selection};
use texere::history::{History, Transaction};
use texere::selection::{Region, Regions};

const CURSORS: [usize; 4] = [1, 10, 100, 1000];

/// About 1 MiB of text in lines of 61 bytes (60 chars + `\n`), as in
/// `text.rs`: 17 189 lines.
fn text() -> String {
    let line = "the quick brown fox jumps over the lazy dog, again and again\n";
    line.repeat((1 << 20) / line.len())
}

/// A document holding `text()` and a tracked set of `cursors` cursors,
/// spread evenly over the lines, one per line, in column 10: moving up
/// and down never makes two of them meet.
fn document(cursors: usize) -> (Document, Selection) {
    let text = text();
    let line_len = text.find('\n').unwrap() + 1;
    let lines = text.len() / line_len;
    let mut positions = (0..cursors).map(|i| (i * lines / cursors) * line_len + 10);
    let first = Region::cursor(positions.next().unwrap());
    let doc = Document::from_str(&text);
    let view = doc.selection(Regions::from_regions(first, positions.map(Region::cursor))).unwrap();
    (doc, view)
}

/// One group per command, `cursors` as the parameter, reported per
/// cursor (one element is one cursor doing the command once).
fn bench(c: &mut Criterion, name: &str, mut command: impl FnMut(&mut Document, &mut Selection)) {
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group(name);
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    for cursors in CURSORS {
        let (mut doc, mut view) = document(cursors);
        group.throughput(Throughput::Elements(cursors as u64));
        group.bench_function(BenchmarkId::from_parameter(cursors), |b| b.iter(|| command(&mut doc, &mut view)));
    }
    group.finish();
}


/// Typing a word of 8 letters at every cursor, one keystroke at a time,
/// and undoing it: the first letter a new step, the others joined to it
/// (`Step::Join`), as vim joins an insert session. Reported per cursor
/// and word.
fn join_word(c: &mut Criterion) {
    let first = insert("w");
    let rest = ["o", "r", "d", "w", "o", "r", "d"].map(|letter| insert(letter).step(Step::Join));
    bench(c, "document_join_word", |doc, view| {
        doc.run(view, first).unwrap();
        for letter in &rest {
            doc.run(view, letter).unwrap();
        }
        doc.undo(view).unwrap();
    });
}



/// Typing "a" at every cursor and undoing it: a new undo step each time,
/// with its inverse, dropped again by the next keystroke (it truncates
/// the redo step).
fn run_insert_and_undo(c: &mut Criterion) {
    bench(c, "document_run_insert_undo", |doc, view| {
        doc.run(view, insert("a")).unwrap();
        doc.undo(view).unwrap();
    });
}

/// `run_insert_and_undo` through `edit_with`: the same edit, "a" at
/// every cursor, from a closure. The difference between the two is
/// what `edit_with` adds: the call, the `Site`, placing the regions on
/// their new text.
fn edit_with_insert_and_undo(c: &mut Criterion) {
    bench(c, "document_edit_with_insert_undo", |doc, view| {
        doc.run(view, edit_with(|_: &Site<'_>| Some("a"))).unwrap();
        doc.undo(view).unwrap();
    });
}

/// Paste with several cursors and undo: a clipboard of one line per
/// cursor (10 bytes each), each cursor given its own line, cloned into
/// the patch, as an editor holding the clipboard as `String`s does.
fn edit_with_paste_and_undo(c: &mut Criterion) {
    let mut group: BenchmarkGroup<WallTime> = c.benchmark_group("document_edit_with_paste_undo");
    group.plot_config(PlotConfiguration::default().summary_scale(AxisScale::Logarithmic));
    for cursors in CURSORS {
        let (mut doc, mut view) = document(cursors);
        let lines: Vec<String> = (0..cursors).map(|i| format!("line {i:05}")).collect();
        let paste = edit_with(|s: &Site<'_>| Some(lines[s.index].clone()));
        group.throughput(Throughput::Elements(cursors as u64));
        group.bench_function(BenchmarkId::from_parameter(cursors), |b| {
            b.iter(|| {
                doc.run(&mut view, paste).unwrap();
                doc.undo(&mut view).unwrap();
            })
        });
    }
    group.finish();
}


/// Backspace at every cursor and undo, from parts: extend each cursor
/// over the char before it, then delete.
fn go_backspace_and_undo(c: &mut Criterion) {
    let backspace = go(Left).extend().when(is_cursor).then(delete());
    bench(c, "document_go_backspace_undo", |doc, view| {
        doc.run(view, backspace).unwrap();
        doc.undo(view).unwrap();
    });
}


/// Down and up again: a column lookup and a line lookup per cursor, the
/// goal column kept.
fn go_up_down(c: &mut Criterion) {
    bench(c, "document_go_up_down", |doc, view| {
        doc.run(view, go(Down)).unwrap();
        doc.run(view, go(Up)).unwrap();
    });
}


/// Right and left again: a scanner per cursor, one char boundary.
fn go_left_right(c: &mut Criterion) {
    bench(c, "document_go_left_right", |doc, view| {
        doc.run(view, go(Right)).unwrap();
        doc.run(view, go(Left)).unwrap();
    });
}

/// The CUA arrows built from parts: a cursor moves, a
/// selection collapses. The cursors here are cursors, so this measures
/// the guard on top of the motion.
fn cua_left_right(c: &mut Criterion) {
    let left = go(Left).when(is_cursor).otherwise(collapse(Start));
    let right = go(Right).when(is_cursor).otherwise(collapse(End));
    bench(c, "document_cua_left_right", |doc, view| {
        doc.run(view, right).unwrap();
        doc.run(view, left).unwrap();
    });
}


/// Shift+right and Shift+left (`.extend()`): the selection grows by a
/// char and shrinks back.
fn go_shift_left_right(c: &mut Criterion) {
    bench(c, "document_go_shift_left_right", |doc, view| {
        doc.run(view, go(Right).extend()).unwrap();
        doc.run(view, go(Left).extend()).unwrap();
    });
}


/// End and Home: the line of every cursor and its edges.
fn go_home_end(c: &mut Criterion) {
    bench(c, "document_go_home_end", |doc, view| {
        doc.run(view, go(LineEnd)).unwrap();
        doc.run(view, go(LineStart)).unwrap();
    });
}

/// One undo group of `keys` keystrokes, typed at the end of the text one
/// at a time and joined (`History::record_merged`), then undone (which
/// composes the group once). Reported per keystroke: with groups
/// composed lazily it should stay flat as groups grow.
///
/// History alone, without the document. The text is a `String` that only grows at the end, so the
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
    let cursor = |at| Regions::cursor(at);
    Transaction::new(text, patch, cursor(i), cursor(i + 1)).unwrap()
}

criterion_group!(benches, join_word, run_insert_and_undo, edit_with_insert_and_undo, edit_with_paste_and_undo, go_backspace_and_undo, go_up_down, go_left_right, cua_left_right, go_shift_left_right, go_home_end, history_group, history_group_eager);
criterion_main!(benches);
