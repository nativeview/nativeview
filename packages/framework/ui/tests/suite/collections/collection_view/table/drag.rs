//! Selecting and filling with a pointer.

use super::*;

/// While people drag, only the key that gives it up means something. It takes nothing else back.
#[test]
fn keys_wait_for_the_end_of_a_drag() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.act(|table| table.select(at(0, 2)));
    sheet.act(|table| table.extend(at(1, 2)));
    let range = Some((at(0, 2), at(1, 2)));
    sheet.pull("deals-knob", (450.0, y_of(1)), &[(450.0, y_of(2)), (450.0, y_of(3))]);
    for key in ["ArrowDown", "Delete", "x", "Meta+a", "Meta+z", "Meta+Enter", "Alt+ArrowDown"] {
        sheet.key("deals-grid", key);
        assert_eq!((sheet.range(), sheet.edited(), sheet.count()), (range, None, 5), "{key}");
    }
    assert!(!sheet.has("deals-menu-item-hide"));
    sheet.key("deals-grid", "Escape");
    sheet.release(450.0, y_of(3));
    assert_eq!((sheet.range(), sheet.amount("c")), (range, EntityValue::Float(30.0)));
    // Now it means the range.
    sheet.key("deals-grid", "Escape");
    assert_eq!(sheet.range(), Some((at(0, 2), at(0, 2))));
}

/// The columns begin at 0, 216 and 348.
fn deals() -> Grid {
    Grid::show(seeing(&["title", "stage", "amount"]))
}

/// Three numbers in the last column are `10`, `20`, `30`. The corner of the first two is at the bottom of line 1.
fn with_knob(sheet: &mut Grid) {
    sheet.act(|table| {
        table.select(at(0, 2));
        table.extend(at(1, 2));
    });
}

#[test]
fn a_drag_selects_everything_on_the_way() {
    let mut sheet = deals();
    sheet.pull("deals-cell-1-0", (100.0, y_of(1)), &[(103.0, y_of(1))]);
    assert_eq!(sheet.range(), Some((at(1, 0), at(1, 0))), "a hand is never quite still");
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 300.0, y_of(3), NONE);
    assert_eq!(sheet.range(), Some((at(1, 0), at(3, 1))));
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 100.0, y_of(0), NONE);
    assert_eq!(sheet.range(), Some((at(0, 0), at(1, 0))), "the cursor stays where it began");
    // Past the last record and the last column, and above the header.
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 5_000.0, 5_000.0, NONE);
    assert_eq!(sheet.range(), Some((at(1, 0), at(4, 2))));
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, -50.0, -50.0, NONE);
    assert_eq!(sheet.range(), Some((at(0, 0), at(1, 0))));
    sheet.release(-50.0, -50.0);
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 300.0, y_of(3), NONE);
    assert_eq!(sheet.range(), Some((at(0, 0), at(1, 0))), "it is over");
    assert_eq!(sheet.cursor(), Some(at(1, 0)));

    // The click that hosts report after a drag selects nothing else.
    let node = sheet.node("deals-cell-3-1");
    sheet.send(|batch, at| batch.push_press_with_detail(SurfaceId::ROOT, node, at, 300.0, 100.0, 1));
    assert_eq!(sheet.range(), Some((at(0, 0), at(1, 0))));
}

#[test]
fn a_drag_to_the_edge_scrolls() {
    let mut sheet = deals();
    sheet.add(300);
    sheet.pull("deals-cell-2-0", (100.0, y_of(2)), &[(100.0, 400.0), (100.0, 599.0)]);
    let first = sheet.range().unwrap().1.record;
    sheet.wait(60);
    let later = sheet.range().unwrap();
    assert!(later.0 == at(2, 0) && later.1.record > first + 10, "{first} and then {later:?}");
    sheet.release(100.0, 599.0);
    let after = sheet.range();
    sheet.wait(20);
    assert_eq!(sheet.range(), after, "it stops when people let go");

    // And back up. The header is no place to drop something, but it scrolls.
    let last = after.unwrap().1.record;
    sheet.pull(&format!("deals-cell-{last}-0"), (100.0, 560.0), &[(100.0, 300.0), (100.0, 5.0)]);
    sheet.wait(400);
    assert_eq!(sheet.range(), Some((at(0, 0), at(last, 0))));
    assert!(sheet.has("deals-cell-0-0"));
    sheet.release(100.0, 5.0);
}

#[test]
fn records_can_go_while_people_drag() {
    let mut sheet = deals();
    sheet.pull("deals-cell-1-0", (100.0, y_of(1)), &[(100.0, y_of(3))]);
    sheet.act(|table| table.collection().delete(["b".into(), "e".into()]).unwrap());
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 100.0, y_of(4), NONE);
    assert_eq!(sheet.range().unwrap().1, at(2, 0), "the last one there is");
    sheet.act(|table| table.collection().delete(["a".into(), "c".into(), "d".into()]).unwrap());
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 100.0, y_of(1), NONE);
    sheet.release(100.0, y_of(1));
    assert_eq!(sheet.range(), None);
}

#[test]
fn the_corner_fills_cells_below() {
    let mut sheet = deals();
    with_knob(&mut sheet);
    sheet.pull("deals-knob", (890.0, 98.0), &[(890.0, y_of(2)), (500.0, y_of(3))]);
    assert_eq!(sheet.amount("d"), EntityValue::Float(40.0), "nothing changes before people let go");
    assert_eq!(sheet.range(), Some((at(0, 2), at(1, 2))));
    sheet.release(500.0, y_of(3));
    assert_eq!((sheet.amount("c"), sheet.amount("d")), (EntityValue::Float(30.0), EntityValue::Float(40.0)));
    assert_eq!(sheet.range(), Some((at(0, 2), at(3, 2))));

    // A single value is repeated.
    sheet.act(|table| table.select(at(0, 2)));
    sheet.pull("deals-knob", (890.0, 64.0), &[(890.0, y_of(2))]);
    sheet.release(890.0, y_of(2));
    assert_eq!((sheet.amount("b"), sheet.amount("c")), (EntityValue::Float(10.0), EntityValue::Float(10.0)));
    sheet.key("deals-grid", "Meta+z");
    assert_eq!((sheet.amount("b"), sheet.amount("c")), (EntityValue::Float(20.0), EntityValue::Float(30.0)));
}

#[test]
fn the_corner_fills_cells_above_and_also_for_a_finger() {
    let mut sheet = deals();
    sheet.act(|table| table.select(at(3, 2)));
    sheet.touch("deals-knob", InteractionEvent::PointerDown, 890.0, 166.0);
    sheet.touch("deals-grid", InteractionEvent::PointerMove, 890.0, y_of(2));
    sheet.touch("deals-grid", InteractionEvent::PointerMove, 890.0, y_of(1));
    sheet.touch("deals-grid", InteractionEvent::PointerUp, 890.0, y_of(1));
    assert_eq!(
        (sheet.amount("a"), sheet.amount("b"), sheet.amount("c")),
        (EntityValue::Float(10.0), EntityValue::Float(40.0), EntityValue::Float(40.0))
    );
}

#[test]
fn a_fill_can_be_given_up() {
    let mut sheet = deals();
    let is_filled = |sheet: &Grid| sheet.amount("c") != EntityValue::Float(30.0);
    sheet.act(|table| table.select(at(0, 2)));
    let knob = (890.0, 64.0);

    // Back to where it began, lost to the system, and with Escape.
    sheet.pull("deals-knob", knob, &[(890.0, y_of(3)), (890.0, y_of(0))]);
    sheet.release(890.0, y_of(0));
    assert!(!is_filled(&sheet));
    sheet.pull("deals-knob", knob, &[(890.0, y_of(3))]);
    sheet.pointer("deals-grid", InteractionEvent::PointerCancel, 890.0, y_of(3), NONE);
    assert!(!is_filled(&sheet));
    sheet.pull("deals-knob", knob, &[(890.0, y_of(3))]);
    sheet.key("deals-grid", "Escape");
    sheet.release(890.0, y_of(3));
    assert!(!is_filled(&sheet));
    assert_eq!(sheet.range(), Some((at(0, 2), at(0, 2))));

    // Where nothing can be changed, there is no corner to drag.
    sheet.allow(|rules| {
        rules.fields.insert("amount".into(), EditOn::NEVER);
    });
    assert!(!sheet.has("deals-knob"));
}

#[test]
fn everything_is_mirrored_from_right_to_left() {
    let mut sheet = Grid::mirrored(seeing(&["title", "stage", "amount"]));
    // The first column is on the right, from 684 to 900.
    sheet.pull("deals-cell-1-0", (800.0, y_of(1)), &[(600.0, y_of(2))]);
    assert_eq!(sheet.range(), Some((at(1, 0), at(2, 1))));
    sheet.release(600.0, y_of(2));
    sheet.click("deals-cell-0-0", 1, NONE);
    sheet.key("deals-grid", "ArrowLeft");
    assert_eq!(sheet.cursor(), Some(at(0, 1)));

    // The edge of a column is on its left.
    sheet.pointer("deals-edge-1", InteractionEvent::PointerDown, 555.0, 16.0, NONE);
    sheet.pointer("deals-edge-1", InteractionEvent::PointerMove, 525.0, 16.0, NONE);
    sheet.pointer("deals-edge-1", InteractionEvent::PointerUp, 525.0, 16.0, NONE);
    assert_eq!(sheet.act(|table| table.width("stage")), Some(162.0));

    sheet.pull("deals-head-0", (800.0, 16.0), &[(700.0, 16.0), (560.0, 16.0)]);
    sheet.release(560.0, 16.0);
    assert_eq!(sheet.act(|table| table.fields()), ["stage", "title", "amount"]);
    sheet.click("deals-cell-0-1", 1, NONE);
    sheet.key("deals-grid", "Alt+ArrowDown");
    let node = sheet.node("deals-menu-item-right");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    assert_eq!(sheet.act(|table| table.fields()), ["title", "stage", "amount"], "right is where the first one is");
}
