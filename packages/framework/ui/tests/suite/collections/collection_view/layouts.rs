//! Layouts of an app, beside the table and the list.

use nativeview_view::{Node, Text};

use super::*;

/// The names of the deals, one below the other, and how many lines there are.
fn names() -> CollectionLayout {
    CollectionLayout::new("names", |frame| {
        let lines = frame.table.read(|shown| {
            (0..shown.outline.len())
                .filter_map(|at| match shown.outline.line(shown.view, at)? {
                    Line::Record { id, .. } => Some(id.clone()),
                    Line::Heading { .. } => None,
                })
                .collect::<Vec<_>>()
        });
        let cells: Vec<AnyView> = lines.unwrap_or_default().iter().map(|id| frame.cell(id, "title")).collect();
        let count = frame.table.lines();
        Node::new()
            .test_id(frame.id(format_args!("names")))
            .child(cells)
            .child(Text(move || frame.say(Phrase::Records { count, number: &count.to_string() })))
            .into_any_view()
    })
}

fn sheet(kind: &str, layouts: Vec<CollectionLayout>) -> Sheet {
    let mut spec = seeing(&["title", "stage"]);
    spec.layout.kind = kind.to_owned();
    Sheet::new(spec, move |table| {
        CollectionView::builder().table(table).layouts(layouts.clone()).test_id("deals").build().into_any_view()
    })
}

fn go_to(sheet: &mut Sheet, kind: &str) {
    let spec = sheet.spec;
    sheet.act(|_| spec.with_mut(|spec| spec.layout.kind = kind.to_owned()));
}

#[test]
fn an_app_adds_a_layout_of_its_own() {
    let mut sheet = sheet("names", vec![names()]);
    assert!(sheet.has("deals-names") && !sheet.has("deals-table") && !sheet.has("deals-list"));
    let html = sheet.html();
    assert!(html.contains(">A<") && html.contains(">E<") && html.contains("5 records"), "{html}");

    go_to(&mut sheet, "table");
    assert!(sheet.has("deals-table") && !sheet.has("deals-names"));
    go_to(&mut sheet, "list");
    assert!(sheet.has("deals-list") && !sheet.has("deals-table"));
    go_to(&mut sheet, "names");
    assert!(sheet.has("deals-names") && !sheet.has("deals-list"));
}

#[test]
fn an_app_can_take_the_place_of_the_table() {
    let own = CollectionLayout::new("table", |frame| names().render(frame));
    let sheet = sheet("table", vec![own]);
    assert!(sheet.has("deals-names") && !sheet.has("deals-table"));
}

#[test]
fn a_layout_that_nobody_knows_follows_the_width() {
    // A view that somebody saved with a newer app.
    let mut sheet = sheet("board", vec![names()]);
    assert!(sheet.has("deals-table"));
    sheet.resize("deals-root", 390.0, 700.0);
    assert!(sheet.has("deals-list") && !sheet.has("deals-table"));
}

#[test]
fn a_layout_shows_nothing_for_a_field_that_is_gone_and_opens_records_only_if_the_app_can() {
    let opened = Rc::new(Cell::new(None));
    let (says, heard) = (Rc::clone(&opened), Rc::new(Cell::new(0)));
    let count = Rc::clone(&heard);
    let own = CollectionLayout::new("open", move |frame| {
        let record = EntityId::from("a");
        says.set(Some(frame.open(&record)));
        Node::new().test_id("own").child(frame.cell(&record, "nothing")).into_any_view()
    });
    let layouts = vec![own];
    let without = sheet("open", layouts.clone());
    assert!(without.has("own"));
    assert_eq!(opened.take(), Some(false));

    let mut spec = seeing(&["title"]);
    spec.layout.kind = "open".to_owned();
    let _with = Sheet::new(spec, move |table| {
        let count = Rc::clone(&count);
        CollectionView::builder()
            .table(table)
            .layouts(layouts.clone())
            .on_open(move |record: EntityId| {
                assert_eq!(record.as_str(), "a");
                count.set(count.get() + 1);
            })
            .build()
            .into_any_view()
    });
    assert_eq!((opened.take(), heard.get()), (Some(true), 1));
}
