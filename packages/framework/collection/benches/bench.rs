//! What a person waits for: opening a view, and seeing an edit in it.

#![allow(clippy::unwrap_used, reason = "the benchmark sets up what it measures")]

use std::collections::BTreeMap;
use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use nativeview_collection::{
    Aggregate, Collection, Environment, Field, FieldType, Group, Schema, Sort, Total, ViewSpec,
    field,
};
use nativeview_query::{EntityId, EntityValue, FieldMap};

const STAGES: [&str; 6] = ["backlog", "todo", "doing", "review", "done", "cancelled"];

type Table = BTreeMap<EntityId, FieldMap>;

fn next(seed: &mut u64, below: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 11) % below
}

fn record(seed: &mut u64, at: usize) -> FieldMap {
    let text = |text: String| EntityValue::Text(text);
    FieldMap::from([
        ("title".to_owned(), text(format!("Record {} of {at}", next(seed, 100_000)))),
        ("stage".to_owned(), text(STAGES[next(seed, 6) as usize].to_owned())),
        ("priority".to_owned(), EntityValue::Int(next(seed, 4) as i64)),
        ("amount".to_owned(), EntityValue::Float(next(seed, 1_000_000) as f64 / 100.0)),
        ("due".to_owned(), EntityValue::Int(20_000 + next(seed, 365) as i64)),
        ("company".to_owned(), text(format!("Company {}", next(seed, 5_000)))),
    ])
}

fn table(records: usize) -> Table {
    let mut seed = 7;
    (0..records)
        .map(|at| (EntityId(format!("rec-{at:07}")), record(&mut seed, at)))
        .collect()
}

fn collection(table: &Table) -> Collection {
    let schema = Schema::new(
        "work",
        vec![
            Field::new("title", FieldType::Text),
            Field::new("stage", FieldType::choice(STAGES)),
            Field::new("priority", FieldType::Integer),
            Field::new("amount", FieldType::Number),
            Field::new("due", FieldType::Date),
            Field::new("company", FieldType::Text),
        ],
    )
    .unwrap();
    let mut collection = Collection::new(schema, Environment::default());
    collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
    collection
}

/// Cards worth more than 2,500, by stage, the most urgent first, with what each column is worth.
fn board() -> ViewSpec {
    ViewSpec {
        filter: Some(field("amount").above(2_500)),
        sort: vec![Sort::ascending("priority"), Sort::descending("amount")],
        groups: vec![Group::new("stage")],
        totals: vec![Total::of(Aggregate::Sum, "amount")],
        ..ViewSpec::default()
    }
}

fn views(c: &mut Criterion) {
    let mut group = c.benchmark_group("collection");
    group.sample_size(10);
    for records in [10_000, 100_000] {
        let table = table(records);
        let by_title = ViewSpec { sort: vec![Sort::ascending("title")], ..ViewSpec::default() };
        for (name, spec) in [("open_board", board()), ("open_sorted_by_text", by_title)] {
            group.bench_function(format!("{name}/{records}"), |b| {
                b.iter_batched_ref(
                    || collection(&table),
                    |collection| black_box(collection.open(spec.clone(), &table)).is_ok(),
                    BatchSize::PerIteration,
                )
            });
        }

        // Nothing has to be read again to group by something else if the columns are there.
        let mut warm = collection(&table);
        warm.open(board(), &table).unwrap();
        group.bench_function(format!("open_second_view/{records}"), |b| {
            b.iter(|| {
                let view = warm.open(board(), &table).unwrap();
                warm.close(view);
            })
        });

        let ids: Vec<&EntityId> = table.keys().collect();
        let mut seed = 11;
        // Two versions of 1,000 records, one after the other, so that every edit does change something.
        let edits: Vec<(&EntityId, [FieldMap; 2])> = ids
            .iter()
            .step_by(records / 1_000)
            .map(|id| (*id, [record(&mut seed, 0), record(&mut seed, 1)]))
            .collect();
        let mut at = 0;
        group.bench_function(format!("edit/{records}"), |b| {
            b.iter(|| {
                let (id, versions) = &edits[at % edits.len()];
                warm.apply([(*id, Some(&versions[at / edits.len() % 2]))]);
                at += 1;
            })
        });
        group.bench_function(format!("edit_1000_at_once/{records}"), |b| {
            let mut round = 0;
            b.iter(|| {
                warm.apply(edits.iter().map(|(id, versions)| (*id, Some(&versions[round % 2]))));
                round += 1;
            })
        });
    }
    group.finish();
}

criterion_group!(benches, views);
criterion_main!(benches);
