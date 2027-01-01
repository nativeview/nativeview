//! What a person waits for at a table: opening it, going from cell to cell, writing, and pasting.

#![allow(clippy::unwrap_used, reason = "the benchmark sets up what it measures")]

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::task::Waker;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use nativeview_collection_view::prelude::*;
use nativeview_query::{
    EntityId, EntityRow, EntityStore, EntityValue, FieldMap, ManualClock, MutationQueue, Shared, SnapshotStamp,
};
use nativeview_reactive::{LocalSignal, ReactiveRuntime, ScopeId, create_child_scope, create_effect, in_scope};

const FIELDS: [&str; 5] = ["title", "stage", "amount", "due", "company"];
const STAGES: [&str; 4] = ["lead", "talks", "won", "lost"];
/// As many lines as a large screen shows.
const ON_SCREEN: usize = 40;

fn id(at: usize) -> EntityId {
    EntityId(format!("deal-{at:07}"))
}

fn deal(at: usize) -> EntityRow {
    let mixed = at.wrapping_mul(0x9E37_79B9) >> 7;
    let fields = FieldMap::from([
        ("title".to_owned(), EntityValue::Text(format!("Deal {}", mixed % 100_000))),
        ("stage".to_owned(), EntityValue::Text(STAGES[mixed % STAGES.len()].to_owned())),
        ("amount".to_owned(), EntityValue::Float((mixed % 1_000_000) as f64)),
        ("due".to_owned(), EntityValue::Int(20_000 + (mixed % 365) as i64)),
        ("company".to_owned(), EntityValue::Text(format!("Company {}", mixed % 5_000))),
    ]);
    EntityRow::new(id(at), fields, 1)
}

fn schema() -> Schema {
    Schema::new("deals", vec![
        Field::new("title", FieldType::Text),
        Field::new("stage", FieldType::choice(STAGES)),
        Field::new("amount", FieldType::Number),
        Field::new("due", FieldType::Date),
        Field::new("company", FieldType::Text),
    ])
    .expect("benchmark setup")
}

/// The deals by stage, the largest first, with what each stage is worth.
fn by_stage() -> ViewSpec {
    ViewSpec {
        sort: vec![Sort::descending("amount")],
        groups: vec![Group::new("stage")],
        totals: vec![Total::of(Aggregate::Sum, "amount")],
        fields: FIELDS.map(str::to_owned).to_vec(),
        ..ViewSpec::default()
    }
}

/// A table on a screen: every line and every cell on it is read by its own effect, as a component does.
struct Screen {
    runtime: ReactiveRuntime,
    component: ScopeId,
    table: UseTable,
    /// How often a cell on the screen was drawn.
    drawn: Rc<Cell<usize>>,
}

impl Screen {
    fn new(store: &EntityStore) -> Self {
        let runtime = ReactiveRuntime::new();
        let component = runtime.run(|| create_child_scope(ScopeId::ROOT).expect("benchmark setup"));
        let drawn = Rc::new(Cell::new(0));
        let count = Rc::clone(&drawn);
        let table = runtime.run(|| in_scope(component, || {
            let deals = use_collection(store, schema(), Environment::default);
            let table = deals.use_table(LocalSignal::new(by_stage()), Rules::default);
            for line in 0..ON_SCREEN {
                for field in FIELDS {
                    let count = Rc::clone(&count);
                    create_effect(move || {
                        let record = table.line(line, |_, line| match line {
                            Line::Record { id, .. } => Some(id.clone()),
                            Line::Heading { .. } => None,
                        });
                        black_box(record.flatten().map(|record| table.value(&record, field)));
                        count.set(count.get() + 1);
                    });
                }
            }
            table
        }));
        let screen = Self { runtime, component, table, drawn };
        screen.frame();
        screen
    }

    fn act<R>(&self, act: impl FnOnce(UseTable) -> R) -> R {
        let result = self.runtime.run(|| in_scope(self.component, || act(self.table)));
        self.frame();
        result
    }

    fn frame(&self) {
        while self.runtime.poll_work(Waker::noop()) {
            self.runtime.flush();
        }
        self.runtime.flush();
    }
}

fn filled(records: usize) -> EntityStore {
    let store = EntityStore::with_outbox(Shared::new(ManualClock::new(1_000)), MutationQueue::with_client_id(1));
    store.apply_table_snapshot("deals", (0..records).map(deal), SnapshotStamp::new(1, 1), true);
    store
}

fn table(c: &mut Criterion) {
    let mut group = c.benchmark_group("table");
    group.sample_size(10);
    for records in [10_000, 100_000] {
        let store = filled(records);
        group.bench_function(format!("open/{records}"), |b| {
            b.iter_batched(|| (), |()| Screen::new(&store), BatchSize::PerIteration);
        });

        let screen = Screen::new(&store);
        assert_eq!(screen.drawn.get(), ON_SCREEN * FIELDS.len());
        let go = |step, extend| assert_eq!(screen.act(|table| table.run(Command::Go { step, extend })), Outcome::Done);
        screen.act(|table| table.select(CellAt { record: records / 2, field: 0 }));
        let mut down = false;
        group.bench_function(format!("next_cell/{records}"), |b| {
            b.iter(|| {
                down = !down;
                go(if down { CursorStep::Down(1) } else { CursorStep::Up(1) }, false);
            });
        });

        // No server takes the changes, so they are thrown away before the next one.
        let forget = || {
            store.with_cache_and_outbox(|cache, outbox| outbox.clear(cache));
            screen.frame();
        };
        // A new title leaves the deal where it is, a new amount moves it.
        for (name, field) in [("write", "title"), ("write_and_move", "amount")] {
            let mut at = 0;
            group.bench_function(format!("{name}/{records}"), |b| {
                b.iter_batched(
                    || {
                        forget();
                        at += 1;
                        let value = match field {
                            "title" => EntityValue::Text(format!("Deal {at}")),
                            _ => EntityValue::Float((at * 7_919 % 1_000_000) as f64),
                        };
                        (id(at * 101 % records), value)
                    },
                    |(id, value)| assert!(screen.act(|table| table.set(&id, field, &value))),
                    BatchSize::PerIteration,
                );
            });
        }

        let mut round = 0;
        group.bench_function(format!("paste_1000/{records}"), |b| {
            b.iter_batched(
                || {
                    forget();
                    round += 1;
                    (0..1_000).map(|at| vec![format!("Pasted {at} in round {round}")]).collect::<Vec<_>>()
                },
                |rows| {
                    screen.act(|table| {
                        table.select(CellAt { record: 0, field: 0 });
                        table.paste(rows);
                    });
                    assert_eq!(screen.act(UseTable::problem), None);
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

criterion_group!(benches, table);
criterion_main!(benches);
