//! Keeping views up to date needs no memory once it has run.
#![cfg(test)]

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

/// A thousand records.
fn collection() -> (BTreeMap<EntityId, FieldMap>, Collection) {
    let schema = Schema::new(
        "deals",
        vec![
            Field::new("title", FieldType::Text),
            Field::new("stage", FieldType::choice(["lead", "won"])),
            Field::new("amount", FieldType::Number),
            Field::new("due", FieldType::Date),
            Field::new("above", FieldType::reference("deals")),
        ],
    )
    .unwrap();
    let table: BTreeMap<EntityId, FieldMap> = (0..1_000)
        .map(|at| (EntityId(format!("r{at:04}")), record(at, "lead", at as f64)))
        .collect();
    let mut collection = Collection::new(schema, Environment::default());
    collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
    (table, collection)
}

#[test]
fn an_edit_and_reading_the_result_allocate_nothing() {
    let (table, mut collection) = collection();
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

#[test]
fn records_below_others_need_no_memory_either() {
    let (mut table, mut collection) = collection();
    let below = |at: usize, above: usize, amount: f64| {
        let above = EntityValue::Ref(EntityId(format!("r{above:04}")));
        let mut record = record(at, "lead", amount);
        record.insert("above".to_owned(), above);
        record
    };
    // Ten at the top, and a tree of ten below each record that is not in the last level.
    for at in 10..1_000 {
        table.insert(EntityId(format!("r{at:04}")), below(at, at / 10, at as f64));
    }
    collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
    let spec = ViewSpec {
        filter: Some(field("amount").at_least(100)),
        nest: Some("above".to_owned()),
        sort: vec![Sort::descending("amount")],
        groups: vec![Group::new("stage")],
        totals: vec![Total::of(Aggregate::Sum, "amount")],
        ..ViewSpec::default()
    };
    let view = collection.open(spec, &table).unwrap();
    let mut outline = Outline::default();
    outline.set_record_open(&"r0007".into(), false);

    let id = EntityId::from("r0050");
    // It moves with the ten below it, does not count any more, and comes back.
    let versions = [below(50, 6, 500.0), below(50, 99, 7.0), below(50, 5, 50.0)];
    let mut around = || {
        for version in &versions {
            collection.apply([(&id, Some(version))]);
        }
        let view = collection.view(view).unwrap();
        outline.update(view);
        let at = outline.find(view, &id, 0).unwrap();
        assert!(outline.line_of(at).is_some_and(|line| outline.line(view, line).is_some()));
        view.root().total(0)
    };
    let warm = around();
    let (total, allocs) = nativeview_test_support::count_allocs(around);
    assert_eq!((total, allocs), (warm, 0));
}
