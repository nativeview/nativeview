//! What a person waits for: opening a view, and seeing an edit in it.

#![allow(clippy::unwrap_used, reason = "the benchmark sets up what it measures")]

use std::collections::BTreeMap;
use std::hint::black_box;

use criterion::{BatchSize, Bencher, Criterion, criterion_group, criterion_main};
use nativeview_collection::{
    Aggregate, Collection, Environment, Field, FieldType, Group, Outline, Schema, Sort, Total, ViewSpec,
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

fn id(at: usize) -> EntityId {
    EntityId(format!("rec-{at:07}"))
}

/// Every tenth record is at the top, the next three are below it, and each of these has two below itself.
fn above(at: usize) -> EntityValue {
    match (at / 10 * 10, at % 10) {
        (_, 0) => EntityValue::Null,
        (top, 1..=3) => EntityValue::Ref(id(top)),
        (top, place) => EntityValue::Ref(id(top + 1 + (place - 4) / 2)),
    }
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
        ("above".to_owned(), above(at)),
    ])
}

fn table(records: usize) -> Table {
    let mut seed = 7;
    (0..records)
        .map(|at| (id(at), record(&mut seed, at)))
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
            Field::new("above", FieldType::reference("work")),
        ],
    )
    .expect("benchmark setup");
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

/// A record with other values, which stands below the same one.
fn edited(at: usize, version: usize) -> FieldMap {
    record(&mut ((at * 2 + version) as u64 + 11), at)
}

/// A record, and what it is changed to and back.
type Versions = (EntityId, [FieldMap; 2]);

/// A thousand of the records, from the one at `first` on.
fn versions(records: usize, first: usize, version: impl Fn(usize, usize) -> FieldMap) -> Vec<Versions> {
    (first..records).step_by(records / 1_000).map(|at| (id(at), [version(at, 0), version(at, 1)])).collect()
}

/// Applies one edit after the other, so that every one of them does change something.
fn edit_each(b: &mut Bencher<'_>, collection: &mut Collection, edits: &[Versions]) {
    let mut at = 0;
    b.iter(|| {
        let (id, versions) = &edits[at % edits.len()];
        collection.apply([(id, Some(&versions[at / edits.len() % 2]))]);
        at += 1;
    });
}

fn edit_all(b: &mut Bencher<'_>, collection: &mut Collection, edits: &[Versions]) {
    let mut round = 0;
    b.iter(|| {
        collection.apply(edits.iter().map(|(id, versions)| (id, Some(&versions[round % 2]))));
        round += 1;
    });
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
        warm.open(board(), &table).expect("benchmark setup");
        group.bench_function(format!("open_second_view/{records}"), |b| {
            b.iter(|| {
                let view = warm.open(board(), &table).expect("benchmark setup");
                warm.close(view);
            })
        });

        let edits = versions(records, 0, edited);
        group.bench_function(format!("edit/{records}"), |b| edit_each(b, &mut warm, &edits));
        group.bench_function(format!("edit_1000_at_once/{records}"), |b| edit_all(b, &mut warm, &edits));
    }
    group.finish();
}

/// The same board, with records below others.
fn nested(c: &mut Criterion) {
    let mut group = c.benchmark_group("nested");
    group.sample_size(10);
    let records = 100_000;
    let table = table(records);
    let spec = ViewSpec { nest: Some("above".to_owned()), ..board() };
    group.bench_function("open", |b| {
        b.iter_batched_ref(
            || collection(&table),
            |collection| black_box(collection.open(spec.clone(), &table)).is_ok(),
            BatchSize::PerIteration,
        )
    });

    let mut warm = collection(&table);
    let view = warm.open(spec, &table).expect("benchmark setup");
    let lowest = versions(records, 9, edited);
    group.bench_function("edit_lowest", |b| edit_each(b, &mut warm, &lowest));
    // Ten records move, because the one above the others sorts elsewhere.
    let top = versions(records, 0, edited);
    group.bench_function("edit_top", |b| edit_each(b, &mut warm, &top));
    group.bench_function("edit_1000_at_once", |b| edit_all(b, &mut warm, &top));
    // Three records go below another one, and back.
    let moved = versions(records, 1, |at, version| {
        let mut record = table[&id(at)].clone();
        record.insert("above".to_owned(), above(at + version * 10));
        record
    });
    group.bench_function("move", |b| edit_each(b, &mut warm, &moved));

    let shown = warm.view(view).expect("benchmark setup");
    let mut outline = Outline::default();
    group.bench_function("lines", |b| b.iter(|| outline.update(black_box(shown))));
    for at in (0..records).step_by(100) {
        outline.set_record_open(&id(at), false);
    }
    group.bench_function("lines_with_closed_records", |b| b.iter(|| outline.update(black_box(shown))));
    group.finish();
}

criterion_group!(benches, views, nested);
criterion_main!(benches);
