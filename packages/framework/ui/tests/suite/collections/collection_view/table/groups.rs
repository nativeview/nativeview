//! Headings, totals, and records below others.

use super::*;

fn with_totals() -> ViewSpec {
    let total = |field: &str, aggregate| Total { field: Some(field.to_owned()), aggregate };
    ViewSpec { totals: vec![total("amount", Aggregate::Sum), total("stage", Aggregate::Filled)], ..by_stage() }
}

#[test]
fn a_heading_says_what_is_below_it() {
    let mut sheet = Grid::show(with_totals());
    // Lines: Lead, a, b, e, Won, c, d.
    assert_eq!(sheet.text("deals-cell-0-0"), "Lead3");
    assert_eq!((sheet.text("deals-cell-0-1"), sheet.text("deals-cell-4-1")), ("80".into(), "70".into()));
    assert_eq!(sheet.text("deals-cell-5-0"), "C");
    let heading = sheet.tag("deals-cell-0-0");
    for part in ["role=\"rowheader\"", "aria-expanded=\"true\"", "aria-level=\"1\"", "aria-rowindex=\"2\""] {
        assert!(heading.contains(part), "{part} is missing in {heading}");
    }

    // Totals follow the values.
    sheet.act(|table| table.set(&"a".into(), "amount", &EntityValue::Float(11.0)));
    assert_eq!(sheet.text("deals-cell-0-1"), "81");
    assert_eq!((sheet.text("deals-total-0"), sheet.text("deals-total-1")), ("5 records".into(), "151".into()));
    assert!(!sheet.text("deals-footer").contains("records"), "it is not said twice");
    sheet.act(|table| table.collection().delete(["b".into()]).unwrap());
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-total-0")), ("Lead2".into(), "4 records".into()));
}

/// The first column does not stay in sight if it takes most of the room, but it still has the names of the lines.
#[test]
fn a_first_column_without_room_for_others_has_the_headings_too() {
    let alone = ViewSpec { fields: vec!["title".into()], ..with_totals() };
    let mut sheet = Grid::show(alone);
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-total-0")), ("Lead3".into(), "5 records".into()));
    assert!(sheet.tag("deals-cell-0-0").contains("role=\"rowheader\""));
    assert!(sheet.tag("deals-cell-1-0").contains("role=\"rowheader\""));
    assert!(sheet.has("deals-add-4"));

    // It gets room, loses it again, and scrolls with the others.
    sheet.act(|table| table.show("stage", 1));
    sheet.act(|table| table.show("amount", 2));
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-cell-0-2")), ("Lead3".into(), "80".into()));
    sheet.resize("deals-body", 300.0, 600.0);
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-cell-4-0")), ("Lead3".into(), "Won2".into()));
    sheet.scroll(160.0, 0.0);
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-cell-0-2")), ("Lead3".into(), "80".into()));
}

#[test]
fn a_group_is_closed_by_a_click_and_by_keys() {
    let mut sheet = Grid::show(by_stage());
    sheet.click("deals-cell-0-0", 1, NONE);
    assert!(sheet.tag("deals-cell-0-0").contains("aria-expanded=\"false\""));
    assert_eq!(sheet.text("deals-cell-1-0"), "Won2");
    sheet.click("deals-cell-0-1", 1, NONE);
    assert_eq!(sheet.text("deals-cell-1-0"), "A", "all of the line can be clicked");
    assert_eq!(sheet.cursor(), None);

    sheet.click("deals-cell-2-0", 1, NONE);
    sheet.key("deals-grid", "Alt+ArrowLeft");
    assert_eq!(sheet.text("deals-cell-1-0"), "Won2");
    sheet.key("deals-grid", "Alt+ArrowRight");
    assert_eq!(sheet.text("deals-cell-1-0"), "A");
}

#[test]
fn a_record_is_added_to_its_group() {
    let mut sheet = Grid::show(by_stage());
    assert!(!sheet.has("deals-add"), "every group has a button of its own");
    let node = sheet.node("deals-add-4");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 5.0, 5.0));
    assert_eq!(sheet.text("deals-cell-4-0"), "Won3");
    let (record, field) = sheet.edited().unwrap();
    assert_eq!(field, "title");
    assert_eq!(sheet.act(|table| table.value(&record.as_str().into(), "stage")), text("won"));

    sheet.act(|table| table.cancel());
    sheet.click("deals-cell-1-0", 1, NONE);
    sheet.key("deals-grid", "Meta+Enter");
    assert_eq!(sheet.text("deals-cell-0-0"), "Lead4");

    sheet.allow(|rules| rules.add = false);
    assert!(!sheet.has("deals-add-0"));
}

#[test]
fn a_drag_goes_over_headings() {
    let mut sheet = Grid::show(by_stage());
    sheet.pull("deals-cell-2-0", (100.0, y_of(2)), &[(100.0, y_of(4))]);
    assert_eq!(sheet.range(), Some((at(1, 0), at(2, 0))), "the record above the heading");
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 100.0, y_of(5), NONE);
    assert_eq!(sheet.range(), Some((at(1, 0), at(3, 0))));
    sheet.pointer("deals-grid", InteractionEvent::PointerMove, 100.0, y_of(0), NONE);
    assert_eq!(sheet.range(), Some((at(0, 0), at(1, 0))), "above the first heading there is only the first record");
    sheet.release(100.0, y_of(0));
}

/// Going up to the first record of a group shows what group it is.
#[test]
fn a_heading_comes_into_sight_with_its_first_record() {
    let mut sheet = Grid::show(by_stage());
    sheet.add(200);
    sheet.scroll(0.0, 3_000.0);
    sheet.act(|table| table.select(at(0, 0)));
    assert!(sheet.has("deals-cell-0-0") && sheet.has("deals-cell-1-0"));
}

#[test]
fn groups_can_be_in_groups() {
    let groups = vec![Group::new("stage"), Group::new("owner")];
    let mut sheet = Grid::show(ViewSpec { groups, ..by_stage() });
    // Lead, Ann Bell, a, b, e, Won, Ann Bell, c, d.
    assert_eq!(sheet.text("deals-cell-1-0"), "Ann Bell3");
    assert!(sheet.tag("deals-cell-1-0").contains("aria-level=\"2\""));
    sheet.click("deals-cell-2-0", 1, NONE);
    sheet.key("deals-grid", "Alt+ArrowLeft");
    assert_eq!(sheet.text("deals-cell-2-0"), "Won2", "the innermost group closes");
}

#[test]
fn records_can_be_below_others() {
    let schema_field = "parent";
    let mut sheet = Grid::show(ViewSpec { nest: Some(schema_field.to_owned()), ..seeing(&["title", "amount"]) });
    sheet.act(|table| {
        let below = EntityValue::Ref("a".into());
        table.set(&"c".into(), schema_field, &below);
        table.set(&"d".into(), schema_field, &below);
    });
    // a, c, d, b, e.
    assert_eq!([0, 1, 2, 3].map(|line| sheet.text(&format!("deals-cell-{line}-0"))), ["A", "C", "D", "B"]);
    assert!(sheet.tag("deals-cell-0-0").contains("aria-expanded=\"true\""));
    assert!(sheet.tag("deals-cell-1-0").contains("aria-level=\"2\""));
    assert!(!sheet.tag("deals-cell-3-0").contains("aria-expanded"));
    let node = sheet.node("deals-open-0");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 5.0, 5.0));
    assert_eq!(sheet.text("deals-cell-1-0"), "B");
    assert_eq!(sheet.cursor(), None);
}
