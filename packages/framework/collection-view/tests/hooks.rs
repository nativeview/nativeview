//! What components see of a collection, and when they run again.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::Waker;

use nativeview_collection_view::prelude::*;
use nativeview_query::{
    CommitOutcome, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, FieldOp, FieldPatch, ManualClock,
    MutationKind, MutationQueue, OutboxError, Shared, SnapshotStamp,
};
use nativeview_reactive::{
    ReactiveRuntime, ScopeId, Signal, create_child_scope, create_effect, dispose_scope, in_scope,
};

fn text(text: &str) -> EntityValue {
    EntityValue::Text(text.to_owned())
}

fn deal(title: &str, stage: &str) -> FieldMap {
    FieldMap::from([("title".to_owned(), text(title)), ("stage".to_owned(), text(stage))])
}

fn set(field: &str, value: &str) -> FieldPatch {
    FieldPatch::from([(field.to_owned(), FieldOp::Set(text(value)))])
}

fn schema() -> Schema {
    let stage = FieldType::choice(["lead", "won"]);
    Schema::new("deals", vec![Field::new("title", FieldType::Text), Field::new("stage", stage)]).unwrap()
}

fn by_stage() -> ViewSpec {
    ViewSpec {
        groups: vec![Group::new("stage")],
        ..ViewSpec::default()
    }
}

/// `lead: a b | won: c`.
fn board(view: ViewRef<'_>) -> String {
    let groups = view.root().groups().map(|group| {
        let EntityValue::Text(stage) = group.value() else { return "none".to_owned() };
        let cards: Vec<&str> = group.records().map(EntityId::as_str).collect();
        format!("{stage}: {}", cards.join(" ")).trim_end().to_owned()
    });
    groups.collect::<Vec<_>>().join(" | ")
}

/// A store with two leads and a won deal, and a component that shows them.
struct App {
    runtime: ReactiveRuntime,
    store: EntityStore,
    component: ScopeId,
    deals: UseCollection,
}

impl App {
    fn new() -> Self {
        Self::with_outbox(MutationQueue::with_client_id(1))
    }

    fn with_outbox(outbox: MutationQueue) -> Self {
        let store = EntityStore::with_outbox(Shared::new(ManualClock::new(1_000)), outbox);
        let rows = [("a", "lead"), ("b", "lead"), ("c", "won")];
        let rows = rows.map(|(id, stage)| EntityRow::new(id, deal(id, stage), 1));
        store.apply_table_snapshot("deals", rows, SnapshotStamp::new(1, 1), true);
        let runtime = ReactiveRuntime::new();
        let (component, deals) = runtime.run(|| {
            let component = create_child_scope(ScopeId::ROOT).unwrap();
            (component, in_scope(component, || use_collection(&store, schema(), Environment::default)))
        });
        Self { runtime, store, component, deals }
    }

    fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        self.runtime.run(|| in_scope(self.component, f))
    }

    /// What a surface does for a frame.
    fn frame(&self) {
        while self.runtime.poll_work(Waker::noop()) {
            self.runtime.flush();
        }
        self.runtime.flush();
    }

    /// Runs `read` as a component does, and keeps all that it returned.
    fn watch<T: 'static>(&self, read: impl Fn() -> T + 'static) -> Rc<RefCell<Vec<T>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let all = Rc::clone(&seen);
        self.run(|| create_effect(move || all.borrow_mut().push(read())));
        self.frame();
        seen
    }
}

fn taken<T>(seen: &Rc<RefCell<Vec<T>>>) -> Vec<T> {
    seen.take()
}

#[test]
fn a_component_runs_again_when_what_it_reads_changes() {
    let app = App::new();
    let deals = app.deals;
    let view = app.run(|| deals.use_view(by_stage));
    let boards = app.watch(move || view.read(board));
    let titles = app.watch(move || deals.with_record(&"a".into(), |deal| deal.unwrap()["title"].clone()));
    let counts = app.watch(move || deals.with(Collection::len));
    assert_eq!(taken(&boards), [Some("lead: a b | won: c".to_owned())]);
    assert_eq!((taken(&titles), taken(&counts)), (vec![text("a")], vec![3]));

    // The board does not show titles.
    app.run(|| deals.write(vec![("a".into(), set("title", "Big one"))])).unwrap();
    app.frame();
    assert_eq!(taken(&boards), []);
    assert_eq!((taken(&titles), taken(&counts)), (vec![text("Big one")], vec![3]));

    app.run(|| deals.write(vec![("a".into(), set("stage", "won"))])).unwrap();
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: b | won: a c".to_owned())]);

    // Writing what is there already moves nothing.
    taken(&titles);
    app.run(|| deals.write(Vec::new())).unwrap();
    app.frame();
    assert_eq!((taken(&boards), taken(&titles), taken(&counts)), (vec![], vec![], vec![3]));
    app.frame();
    assert_eq!(taken(&counts), []);
}

#[test]
fn a_change_is_there_as_soon_as_it_is_written() {
    let app = App::new();
    let deals = app.deals;
    app.run(|| {
        let view = deals.use_view(by_stage);
        let now = || view.read(board).unwrap();
        let ids = deals.insert([deal("d", "lead"), deal("e", "won")]).unwrap();
        assert!(ids.iter().all(EntityId::is_temp));
        let (d, e) = (ids[0].as_str(), ids[1].as_str());
        assert_eq!(now(), format!("lead: a b {d} | won: c {e}"));
        deals.delete(["a".into(), "c".into()]).unwrap();
        assert_eq!(now(), format!("lead: b {d} | won: {e}"));

        // Each of them was one step.
        assert_eq!(deals.undo(), Ok(true));
        assert_eq!(now(), format!("lead: a b {d} | won: c {e}"));
        assert_eq!(deals.undo(), Ok(true));
        assert_eq!(now(), "lead: a b | won: c");
        assert_eq!(deals.undo(), Ok(false));
        assert_eq!(deals.redo(), Ok(true));
        assert_eq!(now(), format!("lead: a b {d} | won: c {e}"));
        assert_eq!(deals.undo(), Ok(true));

        // Different things in one step.
        let patch = set("stage", "won");
        let step = [
            ("a".into(), MutationKind::Patch { patch }),
            ("b".into(), MutationKind::Delete),
        ];
        deals.step(step).unwrap();
        assert_eq!(now(), "lead: | won: a c");
        assert_eq!(deals.undo(), Ok(true));
        assert_eq!(now(), "lead: a b | won: c");
        assert_eq!(deals.redo(), Ok(true));
        assert_eq!(deals.redo(), Ok(false));
    });
}

#[test]
fn cards_are_dropped_in_another_place() {
    let app = App::new();
    app.run(|| {
        let view = app.deals.use_view(by_stage);
        let card = Moved { record: "a".into(), from: vec![text("lead")] };
        view.place(std::slice::from_ref(&card), &[text("won")], None).unwrap();
        assert_eq!(view.read(board).unwrap(), "lead: b | won: a c");
        app.deals.undo().unwrap();
        let nowhere = view.place(&[card], &[text("lost")], None);
        assert_eq!(nowhere, Err(PlaceOrWriteError::Place(PlaceError::NoGroup)));
        assert_eq!(view.read(board).unwrap(), "lead: a b | won: c");
    });
}

#[test]
fn a_change_that_does_not_fit_changes_nothing() {
    let app = App::with_outbox(MutationQueue::with_client_id(1).with_max_queue_len(1));
    app.run(|| {
        let view = app.deals.use_view(by_stage);
        let full = OutboxError::QueueFull { max_len: 1 };
        assert_eq!(app.deals.insert([deal("d", "lead"), deal("e", "won")]), Err(full.clone()));
        assert_eq!(app.deals.delete(["a".into(), "b".into()]), Err(full.clone()));
        let cards = ["a", "b"].map(|id| Moved { record: id.into(), from: vec![text("lead")] });
        let error = view.place(&cards, &[text("won")], None).unwrap_err();
        assert_eq!(error, PlaceOrWriteError::Write(full));
        assert_eq!(error.to_string(), "more than 1 changes would wait for the server");
        assert_eq!(view.read(board).unwrap(), "lead: a b | won: c");
    });
}

#[test]
fn changes_from_another_thread_arrive_before_the_next_frame() {
    let app = App::new();
    let deals = app.deals;
    let view = app.run(|| deals.use_view(by_stage));
    let boards = app.watch(move || view.read(board));
    taken(&boards);
    let store = app.store.clone();
    let from_server = move || {
        store.apply_table_snapshot("deals", [EntityRow::new("d", deal("d", "won"), 2)], SnapshotStamp::new(2, 2), false);
        store.delete_raw("deals", "a");
    };
    std::thread::spawn(from_server).join().unwrap();
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: b | won: c d".to_owned())]);
    app.frame();
    assert_eq!(taken(&boards), []);
}

#[test]
fn a_change_made_while_reading_is_not_lost() {
    let app = App::new();
    let deals = app.deals;
    let view = app.run(|| deals.use_view(by_stage));
    let boards = app.watch(move || view.read(board));
    taken(&boards);
    app.run(|| {
        view.read(|_| deals.write(vec![("a".into(), set("stage", "won"))])).unwrap().unwrap();
    });
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: b | won: a c".to_owned())]);
}

#[test]
fn a_view_follows_what_it_is_asked_for() {
    let app = App::new();
    let deals = app.deals;
    let (field_id, view) = app.run(|| {
        let field_id = Signal::new("stage".to_owned());
        let spec = move || ViewSpec { groups: vec![Group::new(field_id.get())], ..ViewSpec::default() };
        (field_id, deals.use_view(spec))
    });
    let groups = app.watch(move || view.read(|view| view.root().groups().len()));
    let errors = app.watch(move || view.error().is_some());
    assert_eq!((taken(&groups), taken(&errors)), (vec![Some(2)], vec![false]));

    app.run(|| field_id.set("title".to_owned()));
    app.frame();
    assert_eq!((taken(&groups), taken(&errors)), (vec![Some(3)], vec![]));

    // A field that is not there leaves the view as it was, and says why.
    app.run(|| field_id.set("nope".to_owned()));
    app.frame();
    assert_eq!((taken(&groups), taken(&errors)), (vec![], vec![true]));
    // It still is up to date.
    app.run(|| deals.delete(["a".into()])).unwrap();
    app.frame();
    assert_eq!((taken(&groups), taken(&errors)), (vec![Some(2)], vec![]));

    app.run(|| field_id.set("stage".to_owned()));
    app.frame();
    assert_eq!((taken(&groups), taken(&errors)), (vec![Some(2)], vec![false]));
}

#[test]
fn a_view_that_never_opened_shows_nothing() {
    let app = App::new();
    app.run(|| {
        let spec = || ViewSpec { groups: vec![Group::new("nope")], ..ViewSpec::default() };
        let view = app.deals.use_view(spec);
        assert_eq!(view.read(|_| ()), None);
        assert!(view.error().is_some());
        assert_eq!(view.place(&[], &[], None), Err(PlaceOrWriteError::Place(PlaceError::NoView)));
    });
}

#[test]
fn views_follow_the_environment() {
    let app = App::new();
    let rows = [20_000, 20_001].map(|day| {
        let fields = FieldMap::from([("due".to_owned(), EntityValue::Int(day))]);
        EntityRow::new(day.to_string(), fields, 1)
    });
    app.store.apply_table_snapshot("tasks", rows, SnapshotStamp::new(2, 2), true);
    let schema = Schema::new("tasks", vec![Field::new("due", FieldType::Date)]).unwrap();
    let (day, view) = app.run(|| {
        let day = Signal::new(20_000_i64);
        let environment = move || Environment { now_ms: day.get() * 86_400_000, ..Environment::default() };
        let tasks = use_collection(&app.store, schema, environment);
        let today = || ViewSpec { filter: Some(field("due").equals(Formula::Today)), ..ViewSpec::default() };
        (day, tasks.use_view(today))
    });
    let ids = |view: ViewRef<'_>| view.root().records().map(|id| id.as_str().to_owned()).collect::<Vec<_>>();
    let due = app.watch(move || view.read(ids).unwrap());
    assert_eq!(taken(&due), [["20000"]]);
    app.run(|| day.set(20_001));
    app.frame();
    assert_eq!(taken(&due), [["20001"]]);
}

#[test]
fn a_new_record_stays_where_it_is_when_the_server_names_it() {
    let app = App::new();
    let deals = app.deals;
    let view = app.run(|| deals.use_view(by_stage));
    let id = app.run(|| deals.insert([deal("d", "won")])).unwrap().remove(0);
    let boards = app.watch(move || view.read(board));
    taken(&boards);
    app.store.with_cache_and_outbox(|cache, outbox| {
        let token = outbox.begin_dispatch(outbox.mutations()[0].id, 2_000).unwrap();
        let outcome = CommitOutcome { server_id: Some("d".into()), server_row: None, stamp: None };
        assert!(outbox.commit_mutation(cache, token, outcome));
    });
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: a b | won: c d".to_owned())]);
    // A component that still has the old id reads and writes the record.
    app.run(|| {
        deals.write(vec![(id.clone(), set("title", "Dee"))]).unwrap();
        assert_eq!(deals.with_record(&id, |deal| deal.unwrap()["title"].clone()), text("Dee"));
    });
}

#[test]
fn signing_out_empties_every_view() {
    let app = App::new();
    let view = app.run(|| app.deals.use_view(by_stage));
    let boards = app.watch(move || view.read(board));
    taken(&boards);
    app.store.clear();
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: | won:".to_owned())]);
}

#[test]
fn nothing_is_left_when_the_component_goes() {
    let app = App::new();
    let triggers = app.runtime.live_trigger_count();
    let runs = Rc::new(Cell::new(0));
    let inner = app.run(|| {
        let inner = create_child_scope(app.component).unwrap();
        let view = in_scope(inner, || app.deals.use_view(by_stage));
        let ran = Rc::clone(&runs);
        in_scope(inner, || create_effect(move || {
            view.read(|_| ran.set(ran.get() + 1));
        }));
        inner
    });
    app.frame();
    assert_eq!(runs.get(), 1);

    // The view goes before the collection.
    app.runtime.run(|| dispose_scope(inner));
    assert_eq!(app.runtime.live_trigger_count(), triggers);
    app.run(|| app.deals.write(vec![("a".into(), set("stage", "won"))])).unwrap();
    app.frame();
    assert_eq!(runs.get(), 1);

    // And both at once.
    app.run(|| app.deals.use_view(by_stage));
    app.runtime.run(|| dispose_scope(app.component));
    assert_eq!(app.runtime.live_trigger_count(), 0);
    app.store.delete_raw("deals", "a");
    app.frame();
    app.store.undo().unwrap();
    assert!(app.store.gc_unreferenced(u64::MAX) > 0, "nobody watches the table any more");
}
