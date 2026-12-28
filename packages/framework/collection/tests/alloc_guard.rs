//! Keeping views up to date needs no memory once it has run.

#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

use std::collections::BTreeMap;

use nativeview_collection::{
    Aggregate, Collection, Environment, Field, FieldType, Group, GroupBy, Outline, Schema, Sort, Total,
    ViewSpec, field,
};
use nativeview_query::{EntityId, EntityValue, FieldMap};

nativeview_test_support::install_counting_allocator!();

fn record(at: usize, stage: &str, amount: f64) -> FieldMap {
    FieldMap::from([
        ("title".to_owned(), EntityValue::Text(format!("Record {at}"))),
        ("stage".to_owned(), EntityValue::Text(stage.to_owned())),
        ("amount".to_owned(), EntityValue::Float(amount)),
        ("due".to_owned(), EntityValue::Int(at as i64 % 90)),
    ])
}

#[test]
fn an_edit_and_reading_the_result_allocate_nothing() {
    let schema = Schema::new(
        "deals",
        vec![
            Field::new("title", FieldType::Text),
            Field::new("stage", FieldType::choice(["lead", "won"])),
            Field::new("amount", FieldType::Number),
            Field::new("due", FieldType::Date),
        ],
    )
    .unwrap();
    let table: BTreeMap<EntityId, FieldMap> = (0..1_000)
        .map(|at| (EntityId(format!("r{at:04}")), record(at, "lead", at as f64)))
        .collect();
    let mut collection = Collection::new(schema, Environment::default());
    collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
    let board = ViewSpec {
        filter: Some(field("title").contains("rec").and(field("amount").at_least(0))),
        sort: vec![Sort::descending("amount"), Sort::ascending("title")],
        groups: vec![Group::new("stage"), Group::by("due", GroupBy::Month)],
        totals: vec![
            Total::of(Aggregate::Sum, "amount"),
            Total::of(Aggregate::Max, "amount"),
            Total::of(Aggregate::Filled, "due"),
        ],
        ..ViewSpec::default()
    };
    let view = collection.open(board, &table).unwrap();

    let id = EntityId::from("r0500");
    let (won, lead) = (record(500, "won", 7.0), record(500, "lead", 2_000.0));
    let mut back_and_forth = || {
        collection.apply([(&id, Some(&won))]);
        collection.apply([(&id, Some(&lead))]);
        let root = collection.view(view).unwrap().root();
        let mut seen = root.total(0).unwrap();
        for group in root.groups().flat_map(|stage| stage.groups()) {
            seen += group.len() as f64 + group.records().map(|id| id.as_str().len()).sum::<usize>() as f64;
        }
        seen
    };
    // The month in `won` comes and goes, so its group is made each time. One card that stays there prevents that.
    let warm = back_and_forth();
    let (seen, allocs) = nativeview_test_support::count_allocs(&mut back_and_forth);
    assert_eq!(seen, warm);
    assert!(allocs <= 16, "a group that comes and goes, {allocs} allocations");

    let other = EntityId::from("r0530");
    let stays = FieldMap::from_iter(record(500, "won", 1.0));
    collection.apply([(&other, Some(&stays))]);
    // What a table shows is up to date too: its lines, and where the record stands.
    let mut outline = Outline::default();
    let mut back_and_forth = || {
        collection.apply([(&id, Some(&won))]);
        collection.apply([(&id, Some(&lead))]);
        let view = collection.view(view).unwrap();
        outline.update(view);
        let at = outline.find(view, &id, 0).unwrap();
        assert_eq!(outline.record(view, at), Some(&id));
        assert!(outline.line_of(at).is_some_and(|line| outline.line(view, line).is_some()));
        view.root().total(1)
    };
    back_and_forth();
    let (max, allocs) = nativeview_test_support::count_allocs(back_and_forth);
    assert_eq!((max, allocs), (Some(2_000.0), 0));
}
