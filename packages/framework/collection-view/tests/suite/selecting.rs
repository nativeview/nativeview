//! What a table shows, and where people are in it.

use std::collections::BTreeMap;

use nativeview_collection_view::prelude::*;
use nativeview_query::{EntityRow, EntityValue, FieldMap, SnapshotStamp};

use crate::{Sheet, by_stage, deal, seeing, set, sorted, taken, text};

#[test]
fn a_table_shows_the_lines_and_columns_of_its_view() {
    let sheet = Sheet::plain();
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
    sheet.act(|table| table.hide("stage"));
    assert_eq!(sheet.lines(), "A 10 | B 20 | C 30 | D 40 | E 50");
    sheet.act(|table| table.show("done", 0));
    assert_eq!(sheet.act(UseTable::fields), ["done", "title", "amount"]);
    // It is in the spec, where the app finds and saves it.
    assert_eq!(sheet.act(|_| sheet.spec.get().fields), ["done", "title", "amount"]);

    // And what the app changes there is in the table.
    sheet.act(|_| sheet.spec.set(by_stage()));
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2) | C 30 | D 40");
    sheet.act(|table| table.set_open(&[text("lead")], false));
    assert_eq!(sheet.lines(), "lead (3) | won (2) | C 30 | D 40");
    sheet.act(|table| table.set_open(&[text("lead")], true));
    assert_eq!(sheet.act(UseTable::lines), 7);
}

#[test]
fn a_click_on_a_column_sorts_by_it() {
    let sheet = Sheet::plain();
    sheet.click(1, 2);
    sheet.act(|table| table.sort_next("stage", false));
    sheet.act(|table| table.sort_next("amount", true));
    sheet.act(|table| table.sort_next("amount", true));
    assert_eq!(sheet.lines(), "E lead 50 | B lead 20 | A lead 10 | D won 40 | C won 30");
    assert_eq!(sheet.selected(), "B.amount");
    sheet.act(|table| table.sort_by("title", Some(Order::Descending)));
    assert_eq!(sheet.lines(), "E lead 50 | D won 40 | C won 30 | B lead 20 | A lead 10");
    sheet.act(|table| table.sort_by("title", None));
    assert_eq!(sheet.selected(), "B.amount");
}

#[test]
fn a_field_stops_to_sort_and_the_others_go_on() {
    let sheet = Sheet::plain();
    sheet.act(|table| table.sort_next("stage", false));
    sheet.act(|table| table.sort_next("amount", true));
    sheet.act(|table| table.sort_by("amount", None));
    assert_eq!(sheet.act(|table| table.spec().get().sort), [Sort::ascending("stage")]);
    sheet.act(|table| table.sort_by("title", None));
    assert_eq!(sheet.act(|table| table.spec().get().sort), [Sort::ascending("stage")]);
    sheet.act(|table| table.sort_by("title", Some(Order::Descending)));
    assert_eq!(sheet.act(|table| table.spec().get().sort), [Sort::descending("title")]);
}

#[test]
fn columns_are_as_wide_as_people_make_them() {
    let sheet = Sheet::plain();
    let table = sheet.table;
    let widths = sheet.surface.watch(move || table.width("amount"));
    assert_eq!(taken(&widths), [None]);
    sheet.act(|table| table.resize("amount", Some(180.0)));
    assert_eq!(taken(&widths), [Some(180.0)]);
    sheet.act(|table| table.resize("amount", Some(180.2)));
    assert_eq!(taken(&widths), []);
    sheet.act(|table| table.resize("amount", None));
    assert_eq!(taken(&widths), [None]);
    // The last column stays, and it is no reason to run anything.
    sheet.act(|_| sheet.spec.set(seeing(&["title"])));
    taken(&widths);
    sheet.act(|table| table.hide("title"));
    assert_eq!((sheet.act(UseTable::fields), taken(&widths)), (vec!["title".to_owned()], vec![]));
}

#[test]
fn keys_and_clicks_go_around() {
    let sheet = Sheet::plain();
    assert_eq!(sheet.selected(), "nothing");
    assert_eq!(sheet.press("ArrowDown"), Outcome::Done);
    assert_eq!(sheet.selected(), "A.title");
    for (key, expected) in [
        ("ArrowDown", "B.title"), ("ArrowRight", "B.stage"), ("End", "B.amount"), ("Mod+End", "E.amount"),
        ("PageUp", "B.amount"), ("Shift+Tab", "B.stage"), ("Shift+ArrowDown", "B.stage [B C] [stage]"),
        ("Shift+ArrowRight", "B.stage [B C] [stage amount]"), ("Escape", "B.stage"),
        ("Mod+a", "B.stage [A B C D E] [title stage amount]"), ("Home", "B.title"),
    ] {
        assert_eq!(sheet.press(key), Outcome::Done, "{key}");
        assert_eq!(sheet.selected(), expected, "{key}");
    }
    // What means nothing here is for somebody else: to leave the table, or to close the dialog it is in.
    assert_eq!(sheet.press("Escape"), Outcome::Ignored);
    assert_eq!(sheet.press("Shift+Tab"), Outcome::Ignored);
    sheet.click(4, 2);
    assert_eq!(sheet.press("Tab"), Outcome::Ignored);
    sheet.act(|table| table.press(CellAt { record: 2, field: 1 }, 1, true));
    assert_eq!(sheet.selected(), "E.amount [C D E] [stage amount]");
    assert!(sheet.act(|table| table.select_record(&"b".into())));
    assert_eq!(sheet.selected(), "B.amount");
    assert!(!sheet.act(|table| table.select_record(&"nobody".into())));
    assert_eq!(sheet.selected(), "B.amount");
}

#[test]
fn a_change_is_no_news_for_totals_of_a_single_cell() {
    let sheet = Sheet::plain();
    let table = sheet.table;
    let totals = sheet.surface.watch(move || table.totals().map(|totals| (totals.cells, totals.sum)));
    sheet.click(0, 2);
    taken(&totals);
    sheet.act(|table| table.set(&"b".into(), "amount", &EntityValue::Float(25.0)));
    assert_eq!(taken(&totals), []);
    sheet.act(|table| table.extend(CellAt { record: 1, field: 2 }));
    assert_eq!(taken(&totals), [Some((2, 35.0))]);
    sheet.act(|table| table.set(&"b".into(), "amount", &EntityValue::Float(20.0)));
    assert_eq!(taken(&totals), [Some((2, 30.0))]);
}

#[test]
fn an_empty_table_has_no_cells() {
    let sheet = Sheet::plain();
    sheet.act(|_| sheet.surface.store.clear());
    for key in ["ArrowDown", "Tab", "Enter", "x", " ", "Backspace", "Mod+c", "Mod+x", "Mod+d", "Escape"] {
        assert_eq!(sheet.press(key), Outcome::Ignored, "{key}");
    }
    assert_eq!(sheet.act(|table| table.press(CellAt::default(), 2, false)), Outcome::Ignored);
    assert_eq!((sheet.selected().as_str(), sheet.lines().as_str()), ("nothing", ""));
    sheet.act(|table| table.fill(3));
    assert!(!sheet.act(UseTable::delete));
}

#[test]
fn the_table_goes_where_people_go() {
    let sheet = Sheet::new(by_stage());
    let table = sheet.table;
    let places = sheet.surface.watch(move || table.place_to_reveal());
    assert_eq!(taken(&places), [None]);
    sheet.click(3, 1);
    // Two headings stand above the fourth record.
    assert_eq!(taken(&places), [Some((5, 1))]);
    sheet.press("Shift+ArrowUp");
    assert_eq!(taken(&places), [Some((3, 1))]);
    // Also if there is nowhere to go: it can be out of sight.
    sheet.press("Mod+Home");
    sheet.press("ArrowUp");
    assert_eq!(taken(&places), [Some((1, 1)), Some((1, 1))]);
    // To select everything is not to go somewhere, and neither are changes that others make.
    sheet.press("Mod+a");
    taken(&places);
    sheet.act(|table| table.collection().write(vec![("a".into(), set("stage", "won"))]).unwrap());
    assert_eq!(taken(&places), []);
}

#[test]
fn the_cursor_stays_with_its_record() {
    let sheet = Sheet::new(sorted("amount"));
    sheet.click(1, 0);
    let rows = [("b", 45.0), ("f", 5.0)].map(|(id, amount)| {
        let mut fields = deal(&id.to_uppercase(), "lead");
        fields.insert("amount".to_owned(), EntityValue::Float(amount));
        EntityRow::new(id, fields, 2)
    });
    sheet.surface.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(2, 2), false);
    sheet.surface.frame();
    assert_eq!(sheet.lines(), "F lead 5 | A lead 10 | C won 30 | D won 40 | B lead 45 | E lead 50");
    assert_eq!(sheet.selected(), "B.title");
}

#[test]
fn only_those_who_read_something_run_again() {
    let sheet = Sheet::plain();
    let table = sheet.table;
    let lines = sheet.surface.watch(move || table.lines());
    let cursors = sheet.surface.watch(move || table.selection(Selection::cursor));
    let titles = sheet.surface.watch(move || table.value(&"a".into(), "title"));
    let (all, none) = ((1, 1, 1), (0, 0, 0));
    let ran = || (taken(&lines).len(), taken(&cursors).len(), taken(&titles).len());
    assert_eq!(ran(), all);
    // Nobody sorts by the title, so the lines stay.
    sheet.act(|table| table.set(&"a".into(), "title", &text("Alder")));
    assert_eq!(ran(), (0, 0, 1));
    sheet.click(2, 0);
    assert_eq!(ran(), (0, 1, 0));
    sheet.click(2, 0);
    assert_eq!(ran(), none);
    sheet.surface.store.delete_raw("deals", "e");
    sheet.surface.frame();
    assert_eq!(ran().0, 1);
    sheet.surface.frame();
    assert_eq!(ran(), none);
}

#[test]
fn several_cells_add_up() {
    let sheet = Sheet::plain();
    let table = sheet.table;
    let sums = sheet.surface.watch(move || table.totals().map(|totals| (totals.cells, totals.numbers, totals.sum)));
    sheet.click(0, 2);
    assert_eq!(taken(&sums).last(), Some(&None));
    sheet.press("Shift+ArrowDown");
    assert_eq!(taken(&sums).last(), Some(&Some((2, 2, 30.0))));
    sheet.press("Shift+ArrowLeft");
    assert_eq!(taken(&sums).last(), Some(&Some((4, 2, 30.0))));
    // A change from elsewhere counts.
    let more = FieldMap::from([("amount".to_owned(), EntityValue::Float(100.0))]);
    sheet.surface.store.apply_table_snapshot("deals", [EntityRow::new("b", more, 5)], SnapshotStamp::new(5, 5), false);
    sheet.surface.frame();
    assert_eq!(taken(&sums).last(), Some(&Some((4, 2, 110.0))));
}

#[test]
fn rules_can_change() {
    let sheet = Sheet::plain();
    let table = sheet.table;
    let can_add = sheet.surface.watch(move || table.rules(|rules| rules.add));
    sheet.act(|_| sheet.rules.set(Rules::read_only()));
    assert_eq!(taken(&can_add), [true, false]);
    let fields = BTreeMap::from([("title".to_owned(), EditOn::default())]);
    let rules = Rules { fields, ..Rules::read_only() };
    assert!(rules.of("title").is_possible() && !rules.of("amount").is_possible());
    assert!(format!("{rules:?}").contains("title"));
}
