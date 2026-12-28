//! Actions: what a motion makes of the selection.

use super::*;

#[test]
fn actions_place_the_selection() {
    let text = "hello world";
    let sel = Selection::new(2, 5); // he[llo] world, head at 5
    assert_eq!(selection_after(text, sel, go(Right)), Selection::cursor(6));
    assert_eq!(selection_after(text, sel, go(Left)), Selection::cursor(4)); // no collapse first
    assert_eq!(selection_after(text, sel, go(Right).extend()), Selection::new(2, 6));
    assert_eq!(selection_after(text, sel, go(Right).select()), Selection::new(5, 6));
    assert_eq!(selection_after(text, sel, go(Right).on(Start)), Selection::new(3, 5));
    assert_eq!(selection_after(text, sel, go(Left).on(End)), Selection::new(2, 4));
    assert_eq!(selection_after(text, sel, go(Right).on(Anchor)), Selection::new(3, 5));
}

#[test]
fn the_action_can_come_anywhere_among_the_rules() {
    let text = "ab   cd";
    let sel = Selection::cursor(2);
    let early = selection_after(text, sel, go(Right).select().over(' '));
    let late = selection_after(text, sel, go(Right).over(' ').select());
    assert_eq!(early, Selection::new(2, 5));
    assert_eq!(early, late);
}

#[test]
fn start_and_end_never_cross() {
    let text = "hello world";
    // Forward (anchor 2, head 5) and backward (anchor 5, head 2).
    for sel in [Selection::new(2, 5), Selection::new(5, 2)] {
        assert_eq!(selection_after(text, sel, go(Right).by(5).on(Start)), Selection::cursor(5));
        assert_eq!(selection_after(text, sel, go(Left).by(5).on(End)), Selection::cursor(2));
        // Exactly onto the other end: a cursor there too.
        assert_eq!(selection_after(text, sel, go(Right).by(3).on(Start)), Selection::cursor(5));
    }
}

#[test]
fn start_and_end_keep_their_role_in_a_backward_selection() {
    let text = "hello world";
    let back = Selection::new(5, 2); // the head is the start
    assert_eq!(selection_after(text, back, go(Right).on(Start)), Selection::new(5, 3));
    assert_eq!(selection_after(text, back, go(Left).on(End)), Selection::new(4, 2));
    // Growing works from a cursor: the start grows left, the end right.
    let cursor = Selection::cursor(5);
    assert_eq!(selection_after(text, cursor, go(Left).by(2).on(Start)), Selection::new(3, 5));
    assert_eq!(selection_after(text, cursor, go(Right).by(2).on(End)), Selection::new(5, 7));
}

#[test]
fn the_anchor_may_pass_the_head() {
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after("hello world", sel, go(Right).by(5).on(Anchor)), Selection::new(7, 5));
}

#[test]
fn a_failed_motion_leaves_the_selection_under_every_action() {
    let text = "hello world";
    let sel = Selection::new(2, 5);
    assert_eq!(selection_after(text, sel, go(Right).until('x')), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').extend()), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').select()), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').on(Start)), sel);
    assert_eq!(selection_after(text, sel, go(Left).until('x').on(End)), sel);
    assert_eq!(selection_after(text, sel, go(Right).until('x').on(Anchor)), sel);
}

/// The six actions, picked at runtime for the property test.
#[derive(Debug, Clone, Copy)]
enum AnyAction {
    Move,
    Extend,
    Select,
    On(Side),
}

fn any_action() -> impl Strategy<Value = AnyAction> {
    prop_oneof![
        Just(AnyAction::Move),
        Just(AnyAction::Extend),
        Just(AnyAction::Select),
        Just(AnyAction::On(Start)),
        Just(AnyAction::On(End)),
        Just(AnyAction::On(Anchor)),
        Just(AnyAction::On(Head)),
    ]
}

/// `go(dir).by(n)` with `action`, run on `sel`.
fn run_by(text: &str, sel: Selection, action: AnyAction, right: bool, n: usize) -> Selection {
    macro_rules! with_action {
        ($motion:expr) => {
            match action {
                AnyAction::Move => selection_after(text, sel, $motion),
                AnyAction::Extend => selection_after(text, sel, $motion.extend()),
                AnyAction::Select => selection_after(text, sel, $motion.select()),
                AnyAction::On(side) => selection_after(text, sel, $motion.on(side)),
            }
        };
    }
    if right { with_action!(go(Right).by(n)) } else { with_action!(go(Left).by(n)) }
}

proptest! {
    /// Each action against its definition: from the end it starts at,
    /// `by(n)` goes to `to` (or fails, and nothing changes), and the
    /// selection is what the action says.
    #[test]
    fn actions_agree_with_their_definitions(
        chars in prop::collection::vec(prop_oneof![Just('a'), Just('é'), Just('🦀')], 0..20),
        anchor in any::<Index>(),
        head in any::<Index>(),
        action in any_action(),
        right in any::<bool>(),
        n in 0..6usize,
    ) {
        let text: String = chars.iter().collect();
        let boundaries = crate::testing::char_boundaries(&text);
        let sel = Selection::new(boundaries[anchor.index(boundaries.len())], boundaries[head.index(boundaries.len())]);
        let from = match action {
            AnyAction::On(Start) => sel.start(),
            AnyAction::On(End) => sel.end(),
            AnyAction::On(Anchor) => sel.anchor,
            AnyAction::On(Head) => sel.head,
            _ => sel.head,
        };
        // `by(n)` in chars: as far as there are, failing only if none.
        let at = boundaries.iter().position(|&b| b == from).unwrap();
        let to_index = if right { (at + n).min(boundaries.len() - 1) } else { at.saturating_sub(n) };
        let new = run_by(&text, sel, action, right, n);
        if to_index == at && n > 0 {
            prop_assert_eq!(new, sel); // failed: unchanged
            return Ok(());
        }
        let to = boundaries[to_index];
        match action {
            AnyAction::Move => prop_assert_eq!(new, Selection::cursor(to)),
            AnyAction::Extend | AnyAction::On(Head) => prop_assert_eq!(new, Selection::new(sel.anchor, to)),
            AnyAction::Select => prop_assert_eq!(new, Selection::new(from, to)),
            AnyAction::On(Anchor) => prop_assert_eq!(new, Selection::new(to, sel.head)),
            AnyAction::On(Start) => {
                // The end stays; the start goes to `to`, but never past it.
                prop_assert_eq!(new.end(), sel.end());
                prop_assert_eq!(new.start(), to.min(sel.end()));
                if !new.is_cursor() && !sel.is_cursor() {
                    prop_assert_eq!(new.anchor <= new.head, sel.anchor <= sel.head); // the direction stays
                }
            }
            AnyAction::On(End) => {
                prop_assert_eq!(new.start(), sel.start());
                prop_assert_eq!(new.end(), to.max(sel.start()));
                if !new.is_cursor() && !sel.is_cursor() {
                    prop_assert_eq!(new.anchor <= new.head, sel.anchor <= sel.head);
                }
            }
        }
    }
}
