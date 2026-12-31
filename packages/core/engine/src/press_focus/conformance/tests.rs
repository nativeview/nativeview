//! The answers of the reference, written out for the cases that name them.

use super::*;

fn presses(name: &str) -> Vec<(bool, bool)> {
    focus_press_cases().iter().find(|case| case.name == name).expect(name).evaluate()
}

/// Indexes of the samples that move the focus.
fn moves(name: &str) -> Vec<usize> {
    presses(name).iter().enumerate().filter(|(_, (before, after))| *before || *after).map(|(at, _)| at).collect()
}

fn targets(name: &str) -> Vec<(NodeId, NodeId, NodeId)> {
    let cases = focus_target_cases();
    let case = cases.iter().find(|case| case.name == name).expect(name);
    case.presses.iter().zip(case.evaluate().targets).map(|(&(hit, focused), target)| (hit, focused, target)).collect()
}

#[test]
fn a_finger_presses_when_it_lifts() {
    assert_eq!(moves("a tap, and the next one with the same finger"), [2, 4]);
    assert_eq!(moves("a tap on a native control, of which the core does not hear"), [1]);
    assert_eq!(moves("a pen is like a finger"), [1]);
    // The app has not heard of the release then.
    assert_eq!(presses("a pen is like a finger")[1], (true, false));
    assert_eq!(moves("a finger whose release was lost"), [2]);
    assert_eq!(moves("a finger while the button of a mouse is down"), [0, 2]);
}

#[test]
fn a_drag_a_hold_and_two_fingers_are_no_press() {
    assert_eq!(moves("the slop is still a tap, and more is a drag, also back to where it began"), [2, 8]);
    assert_eq!(moves("scrolling: the core takes the finger"), [0; 0]);
    assert_eq!(moves("a finger the core takes without a move, for a menu"), [0; 0]);
    assert_eq!(moves("scrolling: the OS takes the finger"), [3]);
    assert_eq!(moves("a long press, and one that is just not"), [3]);
    assert_eq!(moves("the settings of the OS"), [2]);
    assert_eq!(moves("two fingers are no press, whichever lifts first"), [9]);
    assert_eq!(moves("fingers that take turns are no press until all are up"), [7]);
    assert_eq!(moves("a release without a press"), [0; 0]);
    assert_eq!(moves("a modal does not let the press through"), [0; 0]);
    assert_eq!(moves("what captures the finger at once gets a tap, and what captures it later a gesture"), [2]);
}

#[test]
fn a_mouse_presses_on_the_way_down() {
    assert_eq!(moves("a mouse presses on the way down, with its primary button"), [0]);
    assert_eq!(presses("a mouse presses on the way down, with its primary button")[0], (false, true));
    assert_eq!(moves("a mouse on a modal, on a scrollbar, and on what captures it"), [4]);
}

#[test]
fn an_empty_place_ends_the_edit() {
    let id = |slot| NodeId::new(slot, 0);
    let field = id(4);
    let answers = targets("empty places, fields and focusable nodes of a page");
    let answer = |hit| answers.iter().find(|&&(at, focused, _)| at == hit && focused == field).expect("a press").2;
    for place in [NodeId::NULL, NodeId::ROOT, id(2), id(3), NodeId::new(2, 7), id(1_000)] {
        assert_eq!(answer(place), NodeId::NULL, "{place:?}");
    }
    assert_eq!([answer(field), answer(id(5))], [field; 2], "the field, and the button in it that clears it");
    assert_eq!(answer(id(6)), id(6), "another field");
    assert_eq!([answer(id(7)), answer(id(8))], [id(7); 2], "a button, and its label");
    assert_eq!([answer(id(10)), answer(id(11))], [id(10), id(9)], "a button in a row, and the text of the row");
}

#[test]
fn a_keeper_leaves_the_focus_where_it_is() {
    let id = |slot| NodeId::new(slot, 0);
    for (hit, focused, target) in targets("nodes that keep the focus, and labels and fields in them") {
        let expected = match hit.index() {
            7 | 8 => id(hit.index() as u32),
            _ => focused,
        };
        assert_eq!(target, expected, "{hit:?} while {focused:?} has the focus");
    }
    let targets: Vec<_> = targets("a root that keeps the focus").iter().map(|press| press.2).collect();
    assert_eq!(targets, [NodeId::NULL, id(2), id(2), id(4)], "nothing hit is nothing to keep it");
}

#[test]
fn what_is_off_passes_the_press_on() {
    let id = |slot| NodeId::new(slot, 0);
    let targets: Vec<_> = targets("disabled and hidden nodes").iter().map(|press| press.2).collect();
    assert_eq!(targets, [NodeId::NULL, NodeId::NULL, NodeId::NULL, id(6), id(2), id(6)]);
}
