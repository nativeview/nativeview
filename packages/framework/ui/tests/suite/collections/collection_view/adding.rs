//! Groups that take a new record, and those that no value leads to.

use nativeview_collection_view::prelude::GroupBy;

use super::list::Phone;
use super::*;

/// The deals by how soon they close. It is the first day of 1970, so all of them are in the last group. Before it come
/// today and tomorrow, which have none.
fn by_day(kind: &str) -> ViewSpec {
    let mut spec = ViewSpec { groups: vec![Group::by("closes", GroupBy::Ahead)], ..seeing(&["title", "amount"]) };
    spec.layout.kind = kind.to_owned();
    spec
}

#[test]
fn only_groups_with_a_day_have_a_button_for_a_new_record() {
    for kind in ["table", "list", "gallery", "board"] {
        let mut sheet = Sheet::show(kind, by_day(kind));
        if kind == "board" {
            sheet.resize("deals-board", 1_000.0, 700.0);
        }
        let has = [0, 1, 2].map(|line| sheet.has(&format!("deals-add-{line}")));
        assert_eq!(has, [true, true, false], "{kind}");
        // The line after the last record adds one, too.
        assert!(!sheet.has("deals-new-2"), "{kind}");
        sheet.act(|table| table.spec().with_mut(|spec| spec.groups = vec![Group::new("stage")]));
        assert!(sheet.has("deals-add-0"), "{kind}");
    }
}

/// With the keys, a new record comes to the closest group that takes one.
#[test]
fn a_new_record_next_to_one_that_closes_later_closes_today() {
    let mut phone = Phone::new(by_day("list"));
    phone.act(|table| table.select(CellAt { record: 2, field: 0 }));
    phone.keys("Meta+Enter");
    let (record, problem) = phone.act(|table| (table.editing().map(|editing| editing.record), table.problem()));
    let record = record.unwrap_or_else(|| unreachable!("{problem:?}"));
    assert_eq!((phone.act(|table| table.value(&record, "closes")), problem), (EntityValue::Int(0), None));
}

/// A box where people only start with the keyboard is like any other value: a tap opens the record.
#[test]
fn a_box_is_only_checked_with_a_tap_where_that_edits() {
    let is_done = |phone: &Phone| phone.value("a", "done") == EntityValue::Bool(true);
    let mut phone = Phone::new(seeing(&["title", "done"]));
    phone.tap("deals-line-0-check");
    assert!(is_done(&phone) && phone.opened().is_empty());
    phone.tap("deals-line-0-check");
    assert!(!is_done(&phone));
    let rules = phone.rules;
    phone.act(|_| rules.with_mut(|rules| rules.edit = EditOn { double_click: false, ..EditOn::default() }));
    phone.tap("deals-line-0-check");
    assert!(!is_done(&phone));
    assert_eq!(phone.opened(), "a");
}
