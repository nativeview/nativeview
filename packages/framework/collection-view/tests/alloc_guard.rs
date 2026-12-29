//! Going through a table needs no memory once it has run, and neither does reading what is on the screen again.

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::task::Waker;

use nativeview_collection_view::prelude::*;
use nativeview_query::{EntityId, EntityRow, EntityStore, EntityValue, FieldMap, ManualClock, Shared, SnapshotStamp};
use nativeview_reactive::{LocalSignal, ReactiveRuntime, ScopeId, create_child_scope, create_effect, in_scope};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

const RECORDS: usize = 1_000;

fn filled() -> EntityStore {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let rows = (0..RECORDS).map(|at| {
        let fields = FieldMap::from([
            ("title".to_owned(), EntityValue::Text(format!("Deal {at}"))),
            ("amount".to_owned(), EntityValue::Float(at as f64)),
        ]);
        EntityRow::new(EntityId(format!("deal-{at:04}")), fields, 1)
    });
    store.apply_table_snapshot("deals", rows, SnapshotStamp::new(1, 1), true);
    store
}

#[test]
fn going_from_cell_to_cell_allocates_nothing() {
    let store = filled();
    let schema = Schema::new("deals", vec![Field::new("title", FieldType::Text), Field::new("amount", FieldType::Number)])
        .expect("the fields have different ids");
    let spec = ViewSpec { fields: vec!["title".to_owned(), "amount".to_owned()], ..ViewSpec::default() };
    let runtime = ReactiveRuntime::new();
    let component = runtime.run(|| create_child_scope(ScopeId::ROOT)).expect("the root is there");
    let seen = Rc::new(Cell::new(0));
    let count = Rc::clone(&seen);
    let table = runtime.run(|| in_scope(component, || {
        let table = use_collection(&store, schema, Environment::default).use_table(LocalSignal::new(spec), Rules::default);
        // What a component does that shows where the cursor is.
        create_effect(move || {
            table.selection(|selection| _ = black_box(selection));
            count.set(count.get() + 1);
        });
        table
    }));
    let settle = || {
        while runtime.poll_work(Waker::noop()) {
            runtime.flush();
        }
        runtime.flush();
    };
    settle();
    runtime.run(|| in_scope(component, || table.select(CellAt { record: 500, field: 0 })));
    settle();

    let there_and_back = || {
        // With Shift too, which selects all four cells on the way.
        for extend in [false, true] {
            for step in [CursorStep::Down(1), CursorStep::After, CursorStep::Up(1), CursorStep::Before] {
                let outcome = runtime.run(|| in_scope(component, || table.run(Command::Go { step, extend })));
                assert_eq!(outcome, Outcome::Done);
                settle();
            }
        }
    };
    there_and_back();
    let before = seen.get();
    let ((), allocs) = count_allocs(there_and_back);
    assert_eq!(seen.get(), before + 8, "whoever shows the cursor hears of every step");
    assert_eq!(allocs, 0, "going through a table allocated");

    let (text, allocs) = count_allocs(|| String::from("this one does"));
    assert!(!text.is_empty() && allocs > 0, "the counter counts");
}
