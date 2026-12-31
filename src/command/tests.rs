use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::document::TestDoc;
use crate::selection::{Region, Selection};
use crate::testing::{char_boundaries, text};

mod action;
mod edit;
mod line;
mod modifier;
mod motion;
mod repeat;
mod step;
mod target;
mod then;

/// A document holding `text` with cursors at `cursors`, the first primary.
fn doc_with(text: &str, cursors: &[usize]) -> TestDoc {
    let mut doc = TestDoc::from_str(text);
    let mut cursors = cursors.iter().map(|&c| Region::cursor(c));
    doc.set_selection(Selection::from_regions(cursors.next().unwrap(), cursors));
    doc
}

/// The heads of the view's regions, in order.
fn heads(doc: &TestDoc) -> Vec<usize> {
    doc.selection().iter().map(|s| s.head).collect()
}

/// Run `command` on `text` with a cursor at `at`; where it ended.
fn after(text: &str, at: usize, command: impl Command) -> usize {
    let mut doc = doc_with(text, &[at]);
    doc.run(command);
    heads(&doc)[0]
}

/// A rule picked at runtime, for the property test: the same rules the
/// builders make, applied one after the other, as `Chain` does.
#[derive(Debug, Clone, Copy)]
enum AnyRule {
    By(usize),
    OverSpace,
    OverLetters,
    Until(char),
    Through(char),
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic()
}

impl AnyRule {
    fn apply<D: Direction>(self, s: &mut crate::text::Scanner<'_>) -> bool {
        match self {
            AnyRule::By(n) => By(n).apply::<D>(s),
            AnyRule::OverSpace => Over(' ').apply::<D>(s),
            AnyRule::OverLetters => Over(is_letter).apply::<D>(s),
            AnyRule::Until(c) => Until(c).apply::<D>(s),
            AnyRule::Through(c) => Through(c).apply::<D>(s),
        }
    }

    /// The same rule on a list of chars, `at` a char index; `None` if
    /// it fails. Written plainly, as the definition of each rule.
    fn model(self, chars: &[char], at: usize, right: bool) -> Option<usize> {
        let ahead = |i: usize| if right { chars.get(i).copied() } else { i.checked_sub(1).map(|j| chars[j]) };
        let step = |i: usize| if right { i + 1 } else { i - 1 };
        let mut i = at;
        let skip_while = |mut i: usize, f: &dyn Fn(char) -> bool| {
            while ahead(i).is_some_and(f) {
                i = step(i);
            }
            i
        };
        match self {
            AnyRule::By(n) => {
                let room = if right { chars.len() - at } else { at };
                let moved = n.min(room);
                if moved == 0 && n > 0 {
                    return None;
                }
                Some(if right { at + moved } else { at - moved })
            }
            AnyRule::OverSpace => Some(skip_while(i, &|c| c == ' ')),
            AnyRule::OverLetters => Some(skip_while(i, &is_letter)),
            AnyRule::Until(m) | AnyRule::Through(m) => {
                i = skip_while(i, &|c| c != m);
                ahead(i)?; // the end, no match
                Some(if matches!(self, AnyRule::Through(_)) { step(i) } else { i })
            }
        }
    }
}

fn any_rule() -> impl Strategy<Value = AnyRule> {
    let target = prop_oneof![Just(' '), Just('é'), Just('\n'), Just('🦀')];
    prop_oneof![
        (0..4usize).prop_map(AnyRule::By),
        Just(AnyRule::OverSpace),
        Just(AnyRule::OverLetters),
        target.clone().prop_map(AnyRule::Until),
        target.prop_map(AnyRule::Through),
    ]
}

/// Run `command` on `text` with one region; the region after it.
fn region_after(text: &str, region: Region, command: impl Command) -> Region {
    let mut doc = TestDoc::from_str(text);
    doc.set_selection(Selection::single(region));
    doc.run(command);
    doc.selection().primary()
}

/// The view's regions, in order.
fn regions_of(doc: &TestDoc) -> Vec<Region> {
    doc.selection().iter().copied().collect()
}

#[test]
fn a_command_edits_if_any_part_of_it_does() {
    assert!(!go(Right).edits());
    assert!(!go(Left).when(is_cursor).otherwise(collapse(Start)).times(2).edits());
    assert!(!go(Right).then(go(Left)).step(Step::Join).edits());
    assert!(insert("x").edits() && delete().edits());
    assert!(go(Left).extend().when(is_cursor).then(delete()).edits()); // Backspace
    assert!(insert("()").then(go(Left)).edits());
    let boxed: Box<dyn Command> = Box::new(insert("x"));
    let by_ref: &dyn Command = &*boxed; // through `impl Command for &C`
    assert!(Command::edits(&by_ref));
}

#[test]
fn a_motion_before_an_edit_still_undoes_to_where_the_command_began() {
    let mut doc = TestDoc::from_str("abc");
    doc.set_selection(Selection::cursor(2));
    doc.run(go(Left).extend().when(is_cursor).then(delete())).unwrap(); // Backspace
    assert_eq!(doc.text().to_string(), "ac");
    doc.undo().unwrap();
    assert_eq!(doc.selection(), &Selection::cursor(2));
    // Nested: the outer `then`'s second part edits after a motion.
    let extend_left = go(Left).extend();
    doc.run(go(Right).then(extend_left.then(delete()))).unwrap();
    assert_eq!(doc.text().to_string(), "ab");
    doc.undo().unwrap();
    assert_eq!(doc.selection(), &Selection::cursor(2));
}
