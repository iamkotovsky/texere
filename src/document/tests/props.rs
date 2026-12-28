//! The document against a model, over random keys.

use super::*;

#[derive(Debug, Clone)]
enum Action {
    /// Type this text, joined to the last step or not.
    Insert(String, bool),
    /// Put the selections here, as clicks would: anywhere, even inside
    /// a char or past the end.
    Select(Vec<(Index, Index, bool)>),
    /// Add a cursor here (anywhere, as `Select`).
    AddCursor(Index),
    /// An arrow key: left or right, extending or not.
    Move { left: bool, extend: bool },
    /// An up or down arrow, extending or not.
    Vertical { up: bool, extend: bool },
    /// Home, End, ctrl+Home, ctrl+End (`to` 0..4), extending or not.
    Jump { to: u8, extend: bool },
    /// Backspace (`true`) or the Delete key, joined or not.
    Delete(bool, bool),
    Undo,
    Redo,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        4 => (lines_text(3), any::<bool>()).prop_map(|(typed, join)| Action::Insert(typed, join)),
        1 => prop::collection::vec((any::<Index>(), any::<Index>(), any::<bool>()), 1..5).prop_map(Action::Select),
        1 => any::<Index>().prop_map(Action::AddCursor),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(left, extend)| Action::Move { left, extend }),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(up, extend)| Action::Vertical { up, extend }),
        1 => (0..4u8, any::<bool>()).prop_map(|(to, extend)| Action::Jump { to, extend }),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(backward, join)| Action::Delete(backward, join)),
        1 => Just(Action::Undo),
        1 => Just(Action::Redo),
    ]
}

/// Selections picked by `picks` the way a click would: any offset up to
/// a little past the end of `text`, inside a char or not.
fn pick_selections(text: &str, picks: &[(Index, Index, bool)]) -> SelectionSet {
    let mut all = picks.iter().map(|(a, h, is_cursor)| {
        let anchor = a.index(text.len() + 3);
        Selection::new(anchor, if *is_cursor { anchor } else { h.index(text.len() + 3) })
    });
    let primary = all.next().unwrap();
    SelectionSet::new(primary, all)
}

/// `text` with every selection replaced by `typed`, done by hand on a
/// `String`, back to front so earlier ranges stay put.
fn typed_by_hand(text: &str, selections: &SelectionSet, typed: &str) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        out.replace_range(s.range(), typed);
    }
    out
}

/// `text` after Backspace (`backward`) or Delete, done by hand: every
/// selection's text goes, and the char before (after) every cursor.
fn deleted_by_hand(text: &str, selections: &SelectionSet, backward: bool) -> String {
    let mut out = text.to_string();
    for s in selections.iter().rev() {
        let range = match (s.is_cursor(), backward) {
            (false, _) => s.range(),
            (true, true) => s.head - text[..s.head].chars().next_back().map_or(0, char::len_utf8)..s.head,
            (true, false) => s.head..s.head + text[s.head..].chars().next().map_or(0, char::len_utf8),
        };
        out.replace_range(range, "");
    }
    out
}

/// `selections` after an arrow key, worked out by hand on the `String`.
fn moved_by_hand(text: &str, selections: &SelectionSet, left: bool, extend: bool) -> SelectionSet {
    let step = |pos: usize| {
        if left {
            pos - text[..pos].chars().next_back().map_or(0, char::len_utf8)
        } else {
            pos + text[pos..].chars().next().map_or(0, char::len_utf8)
        }
    };
    selections.transform(|s| match (extend, s.is_cursor(), left) {
        // At the text edge the motion fails: the selection stays as it
        // was, goal and all.
        (true, _, _) | (false, true, _) if step(s.head) == s.head => s,
        (true, _, _) => Selection::new(s.anchor, step(s.head)),
        (false, true, _) => cursor(step(s.head)),
        (false, false, true) => cursor(s.start()),
        (false, false, false) => cursor(s.end()),
    })
}

/// `selections` after an up or down arrow, worked out by hand on the
/// `String`: lines from `split('\n')`, columns as char counts. A
/// selection collapses first (its goal goes with it); past the first or
/// last line the head goes to the text edge, keeping the goal.
fn vertical_by_hand(text: &str, selections: &SelectionSet, up: bool, extend: bool) -> SelectionSet {
    let lines: Vec<&str> = text.split('\n').collect();
    let starts: Vec<usize> = lines.iter().scan(0, |at, l| { let s = *at; *at += l.len() + 1; Some(s) }).collect();
    let line_of = |pos: usize| text[..pos].matches('\n').count();
    let column_of = |pos: usize| text[starts[line_of(pos)]..pos].chars().count();
    let at_column = |line: usize, col: usize| {
        starts[line] + lines[line].chars().take(col).map(char::len_utf8).sum::<usize>()
    };
    selections.transform(|s| {
        let from = if extend || s.is_cursor() { s.head } else if up { s.start() } else { s.end() };
        let goal = if extend || s.is_cursor() { s.goal } else { None }.unwrap_or(column_of(from));
        let line = line_of(from);
        let anchor = |target| if extend { s.anchor } else { target };
        if up && line == 0 {
            Selection::new(anchor(0), 0).with_goal(goal)
        } else if !up && line + 1 == lines.len() {
            Selection::new(anchor(text.len()), text.len()).with_goal(goal)
        } else {
            let target = at_column(if up { line - 1 } else { line + 1 }, goal);
            Selection::new(anchor(target), target).with_goal(goal)
        }
    })
}

/// `selections` after Home, End, ctrl+Home or ctrl+End (`to` 0..4),
/// worked out by hand on the `String`.
fn jumped_by_hand(text: &str, selections: &SelectionSet, to: u8, extend: bool) -> SelectionSet {
    selections.transform(|s| {
        let head = match to {
            0 => text[..s.head].rfind('\n').map_or(0, |i| i + 1),
            1 => text[s.head..].find('\n').map_or(text.len(), |i| s.head + i),
            2 => 0,
            _ => text.len(),
        };
        Selection::new(if extend { s.anchor } else { head }, head)
    })
}

/// The model of the history: every version of the text, and the
/// selections before and after each step.
struct Model {
    versions: Vec<String>,
    /// steps[i]: the selections before and after versions[i] → versions[i + 1].
    steps: Vec<(SelectionSet, SelectionSet)>,
    at: usize,
}

impl Model {
    /// An edit took the text from the current version to `new`
    /// (`changed`: it was recorded), the selections from `before` to
    /// `after`. With `join` it joins the last step if history can:
    /// nothing was undone and the selections continue. (No save point
    /// here: nothing is saved but the start, which no step ends at.)
    fn edit(&mut self, join: bool, changed: bool, new: String, before: SelectionSet, after: SelectionSet) {
        if !changed {
            return;
        }
        let joins = join
            && self.at > 0
            && self.at + 1 == self.versions.len()
            && self.steps[self.at - 1].1 == before;
        if joins {
            self.versions[self.at] = new;
            self.steps[self.at - 1].1 = after;
        } else {
            self.versions.truncate(self.at + 1);
            self.steps.truncate(self.at);
            self.versions.push(new);
            self.steps.push((before, after));
            self.at += 1;
        }
    }
}

/// `step` for a join flag.
fn step(join: bool) -> Step {
    if join { Step::Join } else { Step::New }
}

proptest! {
    /// Typing, deleting (joined or not), selecting, moving, undo and redo,
    /// against the model, the keys made of commands. Every returned patch
    /// takes the previous text to the new one.
    #[test]
    fn the_document_agrees_with_a_model(start in lines_text(12), actions in prop::collection::vec(action(), 0..30)) {
        let mut doc = Document::from_str(&start);
        let mut model = Model { versions: vec![start.clone()], steps: Vec::new(), at: 0 };
        for action in actions {
            let old = doc.text().to_string();
            let before = doc.selections().clone();
            match action {
                Action::Insert(typed, join) => {
                    let patch = doc.run(insert(typed.as_str()).step(step(join)));
                    let new = typed_by_hand(&old, &before, &typed);
                    prop_assert_eq!(patch.map_or(Ok(old.clone()), |p| p.apply(&old)).unwrap(), new.clone());
                    for s in doc.selections() {
                        prop_assert!(s.is_cursor());
                        prop_assert_eq!(&new[s.head - typed.len()..s.head], typed.as_str());
                    }
                    let changed = new != old || before.iter().any(|s| !s.is_cursor());
                    model.edit(join, changed, new, before, doc.selections().clone());
                }
                Action::Delete(backward, join) => {
                    let patch = if backward {
                        doc.run(go(Left).extend().when(is_cursor).then(delete()).step(step(join)))
                    } else {
                        doc.run(go(Right).extend().when(is_cursor).then(delete()).step(step(join)))
                    };
                    let new = deleted_by_hand(&old, &before, backward);
                    prop_assert_eq!(patch.map_or(Ok(old.clone()), |p| p.apply(&old)).unwrap(), new.clone());
                    prop_assert!(doc.selections().iter().all(|s| s.is_cursor()));
                    model.edit(join, new != old, new, before, doc.selections().clone());
                }
                Action::Select(picks) => doc.set_selections(pick_selections(&old, &picks)),
                Action::AddCursor(pos) => {
                    let pos = pos.index(old.len() + 3);
                    doc.add_cursor(pos);
                    let snapped = (0..=pos.min(old.len())).rev().find(|&i| old.is_char_boundary(i)).unwrap();
                    prop_assert!(doc.selections().primary().range().contains(&snapped) || doc.selections().primary().end() == snapped);
                }
                Action::Move { left, extend } => {
                    if left { move_left(&mut doc, extend) } else { move_right(&mut doc, extend) }
                    prop_assert_eq!(doc.selections(), &moved_by_hand(&old, &before, left, extend));
                }
                Action::Vertical { up, extend } => {
                    if up { move_up(&mut doc, extend) } else { move_down(&mut doc, extend) }
                    prop_assert_eq!(doc.selections(), &vertical_by_hand(&old, &before, up, extend));
                }
                Action::Jump { to, extend } => {
                    match to {
                        0 => move_line_start(&mut doc, extend),
                        1 => move_line_end(&mut doc, extend),
                        2 => move_text_start(&mut doc, extend),
                        _ => move_text_end(&mut doc, extend),
                    }
                    prop_assert_eq!(doc.selections(), &jumped_by_hand(&old, &before, to, extend));
                }
                Action::Undo => {
                    let patch = doc.undo();
                    prop_assert_eq!(patch.is_some(), model.at > 0);
                    if let Some(patch) = patch {
                        model.at -= 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at].0);
                    }
                }
                Action::Redo => {
                    let patch = doc.redo();
                    prop_assert_eq!(patch.is_some(), model.at + 1 < model.versions.len());
                    if let Some(patch) = patch {
                        model.at += 1;
                        prop_assert_eq!(patch.apply(&old).unwrap(), model.versions[model.at].clone());
                        prop_assert_eq!(doc.selections(), &model.steps[model.at - 1].1);
                    }
                }
            }
            prop_assert_eq!(doc.text().to_string(), model.versions[model.at].clone());
            for s in doc.selections() {
                prop_assert!(s.end() <= doc.text().len() && doc.text().is_char_boundary(s.start()) && doc.text().is_char_boundary(s.end()));
            }
        }
    }
}
