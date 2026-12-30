//! Records are added to groups, also where a group stands for many values.

use super::*;

/// Deals by when they are due: earlier, today and in 5 days. Nobody can say which day "earlier" is.
fn by_due(more: Vec<Group>, hide_empty: bool) -> Sheet {
    let groups = more.into_iter().chain([Group { hide_empty, ..Group::by("due", GroupBy::Ahead) }]).collect();
    let sheet = Sheet::new(ViewSpec { groups, ..seeing(&["title"]) });
    // It is the first day of 1970 here.
    for (record, due) in [("a", -3), ("b", -2), ("c", 0), ("d", 5), ("e", 5)] {
        assert!(sheet.act(|table| table.set(&record.into(), "due", &EntityValue::Int(due))));
    }
    sheet
}

fn day(away: i64) -> EntityValue {
    EntityValue::Int(away)
}

#[test]
fn records_are_only_added_where_a_value_says_that_they_are_there() {
    let sheet = by_due(Vec::new(), false);
    let can = |group: &[EntityValue]| sheet.act(|table| table.can_add_to(group));
    // Earlier, today, tomorrow, and the next 7 days.
    assert_eq!([-1, 0, 1, 2].map(|start| can(&[day(start)])), [false, true, true, false]);
    assert!(can(&[EntityValue::Null]) && can(&[]) && !can(&[text("nowhere")]));
    assert_eq!(sheet.act(|table| table.add_record(&[day(2)])), None);
    assert_eq!(sheet.problem(), Some(Problem::Failed(PlaceOrWriteError::Place(PlaceError::Ambiguous("due".into())))));

    // Whoever shows a button for it hears when the rules change.
    let seen = sheet.surface.watch({
        let table = sheet.table;
        move || table.can_add_to(&[day(0)])
    });
    sheet.act(|_| sheet.rules.with_mut(|rules| rules.add = false));
    assert_eq!(taken(&seen), [true, false]);
}

/// Where people are, no record can be added: it comes to the closest group that takes one.
#[test]
fn a_record_is_added_as_close_as_can_be() {
    let sheet = by_due(Vec::new(), false);
    let due = |line: Option<usize>| {
        let new = sheet.act(|table| table.add_near(line)).unwrap_or_else(|| panic!("{:?}", sheet.problem()));
        let due = sheet.act(|table| table.value(&new, "due"));
        sheet.act(UseTable::leave);
        sheet.undo();
        due
    };
    // Lines: earlier, A, B, today, C, tomorrow, the next 7 days, D, E.
    assert_eq!([None, Some(0), Some(1), Some(4), Some(5), Some(7)].map(due), [0, 0, 0, 0, 1, 0].map(day));

    // Pasted lines go there as well.
    sheet.click(4, 0);
    sheet.paste(&[&["E"], &["F"]]);
    assert_eq!(sheet.problem(), None);

    // Without a group that takes one, it has no date.
    let sheet = by_due(Vec::new(), true);
    sheet.act(|table| table.set(&"c".into(), "due", &day(5)));
    let new = sheet.act(|table| table.add_near(Some(1))).unwrap();
    assert_eq!(sheet.act(|table| table.value(&new, "due")), EntityValue::Null);
}

/// A group with others in it gives the record to the first of those that takes one, and stays the group people meant.
#[test]
fn a_record_that_is_added_to_an_outer_group_stays_in_it() {
    let sheet = by_due(vec![Group::new("stage")], true);
    let can = |group: &[EntityValue]| sheet.act(|table| table.can_add_to(group));
    assert!(can(&[text("won")]) && can(&[text("lead")]) && !can(&[text("lead"), day(-1)]));
    let added = |add: &dyn Fn(UseTable) -> Option<EntityId>| {
        let new = sheet.act(|table| add(table)).unwrap_or_else(|| panic!("{:?}", sheet.problem()));
        let values = ["stage", "due"].map(|field| sheet.act(|table| table.value(&new, field)));
        sheet.act(UseTable::leave);
        sheet.undo();
        values
    };
    // Won has C today. Lead has only what is earlier and later.
    assert_eq!(added(&|table| table.add_record(&[text("won")])), [text("won"), day(0)]);
    assert_eq!(added(&|table| table.add_record(&[text("lead")])), [text("lead"), EntityValue::Null]);
    assert_eq!(added(&|table| table.add_near(Some(2))), [text("lead"), EntityValue::Null]);
}
