//! What components see of a collection, and when they run again.

use std::cell::Cell;
use std::ops::Deref;
use std::rc::Rc;

use nativeview_collection_view::prelude::*;
use nativeview_query::{
    CommitOutcome, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, MutationKind, MutationQueue, OutboxError, SnapshotStamp,
};
use nativeview_reactive::{LocalSignal, Signal, create_child_scope, create_effect, dispose_scope, in_scope};

use crate::{Surface, deal, place_at, set, taken, text};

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
    surface: Surface,
    deals: UseCollection,
}

impl Deref for App {
    type Target = Surface;

    fn deref(&self) -> &Surface {
        &self.surface
    }
}

impl App {
    fn new() -> Self {
        Self::with_outbox(MutationQueue::with_client_id(1))
    }

    fn with_outbox(outbox: MutationQueue) -> Self {
        let surface = Surface::new(outbox);
        let rows = [("a", "lead"), ("b", "lead"), ("c", "won")];
        let rows = rows.map(|(id, stage)| EntityRow::new(id, deal(id, stage), 1));
        surface.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(1, 1), true);
        let deals = surface.run(|| use_collection(&surface.store, schema(), Environment::default));
        Self { surface, deals }
    }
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
        view.place(std::slice::from_ref(&card), place_at(&[text("won")], None)).unwrap();
        assert_eq!(view.read(board).unwrap(), "lead: b | won: a c");
        app.deals.undo().unwrap();
        let nowhere = view.place(&[card], place_at(&[text("lost")], None));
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
        let error = view.place(&cards, place_at(&[text("won")], None)).unwrap_err();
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
fn columns_and_layouts_are_no_reason_to_read_all_records_again() {
    let app = App::new();
    let deals = app.deals;
    let (spec, view) = app.run(|| {
        let spec = LocalSignal::new(by_stage());
        (spec, deals.use_view(move || spec.get()))
    });
    // A view counts its changes. One that opens again starts from the beginning.
    for title in ["x", "y", "z"] {
        app.run(|| deals.write(vec![("a".into(), set("stage", "won")), ("b".into(), set("title", title))])).unwrap();
        app.run(|| deals.write(vec![("a".into(), set("stage", "lead"))])).unwrap();
    }
    let seen = app.watch(move || {
        view.read(|view| (view.revision(), view.spec().fields.len(), view.spec().layout.kind.clone())).unwrap()
    });
    let errors = app.watch(move || view.error().is_some());
    let count = taken(&seen)[0].0;
    taken(&errors);
    assert!(count > 3, "{count}");
    let ask = |change: &dyn Fn(&mut ViewSpec)| {
        app.run(|| spec.with_mut(|spec| change(spec)));
        app.frame();
    };
    ask(&|spec| spec.fields = vec!["title".to_owned()]);
    ask(&|spec| spec.layout.kind = "list".to_owned());
    let same = |fields, kind: &str| (count, fields, kind.to_owned());
    assert_eq!(taken(&seen), [same(1, ""), same(1, "list")]);
    // The error of what was asked for in between goes.
    ask(&|spec| spec.groups = vec![Group::new("nope")]);
    ask(&|spec| (spec.groups, spec.fields) = (by_stage().groups, Vec::new()));
    assert_eq!((taken(&seen), taken(&errors)), (vec![same(0, "list")], vec![true, false]));
    // Everything else changes what is shown.
    let others: [&dyn Fn(&mut ViewSpec); 4] = [
        &|spec| spec.sort = vec![Sort::ascending("title")],
        &|spec| spec.filter = Some(field("title").equals("a")),
        &|spec| spec.totals = vec![Total::count()],
        &|spec| spec.groups.clear(),
    ];
    for other in others {
        ask(other);
        assert!(taken(&seen).pop().unwrap().0 < count);
    }
}

#[test]
fn a_view_that_never_opened_shows_nothing() {
    let app = App::new();
    app.run(|| {
        let spec = || ViewSpec { groups: vec![Group::new("nope")], ..ViewSpec::default() };
        let view = app.deals.use_view(spec);
        assert_eq!(view.read(|_| ()), None);
        assert!(view.error().is_some());
        assert_eq!(view.place(&[], place_at(&[], None)), Err(PlaceOrWriteError::Place(PlaceError::NoView)));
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
fn a_change_of_a_record_is_no_news_for_who_reads_the_environment() {
    let app = App::new();
    let (day, deals) = app.run(|| {
        let day = Signal::new(20_000_i64);
        let environment = move || Environment { now_ms: day.get() * 86_400_000, ..Environment::default() };
        (day, use_collection(&app.store, schema(), environment))
    });
    let today = app.watch(move || deals.environment(Environment::today));
    assert_eq!(taken(&today), [20_000]);
    app.run(|| deals.write(vec![("a".into(), set("title", "Ada"))])).unwrap();
    app.frame();
    assert_eq!(taken(&today), []);
    app.run(|| day.set(20_001));
    app.frame();
    assert_eq!(taken(&today), [20_001]);
}

#[test]
fn a_new_record_stays_where_it_is_when_the_server_names_it() {
    let app = App::new();
    let deals = app.deals;
    let view = app.run(|| deals.use_view(by_stage));
    let id = app.run(|| deals.insert([deal("d", "won")])).unwrap().remove(0);
    let boards = app.watch(move || view.read(board));
    taken(&boards);
    server_names(&app.store, &id, "d");
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: a b | won: c d".to_owned())]);
    // A component that still has the old id reads and writes the record.
    app.run(|| {
        deals.write(vec![(id.clone(), set("title", "Dee"))]).unwrap();
        assert_eq!(deals.with_record(&id, |deal| deal.unwrap()["title"].clone()), text("Dee"));
    });
}

/// Gives a new record the id that the server has for it.
fn server_names(store: &EntityStore, record: &EntityId, id: &str) {
    store.with_cache_and_outbox(|cache, outbox| {
        let mutation = outbox.mutations().iter().find(|mutation| mutation.record_id == *record).unwrap().id;
        let token = outbox.begin_dispatch(mutation, 2_000).unwrap();
        let outcome = CommitOutcome { server_id: Some(id.into()), server_row: None, stamp: None };
        assert!(outbox.commit_mutation(cache, token, outcome));
    });
}

/// The page of a new deal, with its tasks. Nobody has to give it another id.
#[test]
fn a_filter_follows_a_new_record_when_the_server_names_it() {
    let app = App::new();
    let deals = app.deals;
    let schema = Schema::new(
        "tasks",
        vec![Field::new("title", FieldType::Text), Field::new("deal", FieldType::reference("deals"))],
    )
    .unwrap();
    let deal_id = app.run(|| deals.insert([deal("d", "won")])).unwrap().remove(0);
    let (look, page, tasks) = app.run(|| {
        let look = Signal::new("list".to_owned());
        let id = deal_id.clone();
        let page = deals.use_view(move || ViewSpec { filter: Some(Formula::Id.equals(id.clone())), ..ViewSpec::default() });
        let id = deal_id.clone();
        let tasks = use_collection(&app.store, schema, Environment::default).use_view(move || ViewSpec {
            filter: Some(field("deal").equals(id.clone())),
            layout: Layout { kind: look.get(), ..Layout::default() },
            ..ViewSpec::default()
        });
        (look, page, tasks)
    });
    let ids = |view: ViewRef<'_>| view.root().records().map(|id| id.as_str().to_owned()).collect::<Vec<_>>();
    let add = || {
        app.run(|| {
            let (mut new, others) = tasks.fields_at(place_at(&[], None), 1).unwrap();
            assert!(others.is_empty());
            new[0].insert("title".to_owned(), text("Call"));
            tasks.collection().insert(new).unwrap().remove(0)
        })
    };
    let name = |id: &EntityId| id.as_str().to_owned();
    let first = add();
    let pages = app.watch(move || page.read(ids).unwrap());
    let lists = app.watch(move || tasks.read(ids).unwrap());
    assert_eq!((taken(&pages), taken(&lists)), (vec![vec![name(&deal_id)]], vec![vec![name(&first)]]));

    server_names(&app.store, &deal_id, "d");
    app.frame();
    assert_eq!(taken(&pages), [["d"]]);
    app.run(|| assert_eq!(tasks.read(ids).unwrap(), [name(&first)]));
    // The next one belongs to it, too. So it does after the view is laid out in another way, by its old id.
    let second = add();
    app.run(|| assert_eq!(tasks.read(ids).unwrap(), [name(&first), name(&second)]));
    app.run(|| look.set("table".to_owned()));
    app.frame();
    app.run(|| {
        assert_eq!(tasks.read(|view| view.spec().layout.kind.clone()).unwrap(), "table");
        assert_eq!(tasks.read(ids).unwrap(), [name(&first), name(&second)]);
        let deal = tasks.collection().with_record(&second, |task| task.unwrap()["deal"].clone());
        assert_eq!(deal, EntityValue::Ref("d".into()));
    });
}

/// Somebody else adds a task to the deal, and that arrives before this device hears what id the deal got.
#[test]
fn a_filter_finds_what_came_before_the_new_id() {
    let app = App::new();
    let id = app.run(|| app.deals.insert([deal("d", "won")])).unwrap().remove(0);
    let schema = Schema::new("tasks", vec![Field::new("deal", FieldType::reference("deals"))]).unwrap();
    let deal = id.clone();
    let view = app.run(|| {
        use_collection(&app.store, schema, Environment::default)
            .use_view(move || ViewSpec { filter: Some(field("deal").equals(deal.clone())), ..ViewSpec::default() })
    });
    let fields = FieldMap::from([("deal".to_owned(), EntityValue::Ref("d".into()))]);
    app.store.apply_table_snapshot("tasks", [EntityRow::new("t", fields, 3)], SnapshotStamp::new(3, 3), false);
    app.frame();
    let ids = |view: ViewRef<'_>| view.root().records().map(|id| id.as_str().to_owned()).collect::<Vec<_>>();
    app.run(|| assert_eq!(view.read(ids).unwrap(), [] as [&str; 0]));
    server_names(&app.store, &id, "d");
    app.frame();
    app.run(|| assert_eq!(view.read(ids).unwrap(), ["t"]));
}

/// The deal gets its id before there is a task.
#[test]
fn a_filter_knows_the_new_id_when_the_first_record_comes() {
    let app = App::new();
    let id = app.run(|| app.deals.insert([deal("d", "won")])).unwrap().remove(0);
    let schema = Schema::new("tasks", vec![Field::new("deal", FieldType::reference("deals"))]).unwrap();
    let deal = id.clone();
    let view = app.run(|| {
        use_collection(&app.store, schema, Environment::default)
            .use_view(move || ViewSpec { filter: Some(field("deal").equals(deal.clone())), ..ViewSpec::default() })
    });
    server_names(&app.store, &id, "d");
    app.frame();
    let fields = FieldMap::from([("deal".to_owned(), EntityValue::Ref("d".into()))]);
    app.store.apply_table_snapshot("tasks", [EntityRow::new("t", fields, 3)], SnapshotStamp::new(3, 3), false);
    app.frame();
    let ids = |view: ViewRef<'_>| view.root().records().map(|id| id.as_str().to_owned()).collect::<Vec<_>>();
    app.run(|| assert_eq!(view.read(ids).unwrap(), ["t"]));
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

#[test]
fn whoever_reads_a_record_by_its_first_name_still_hears_of_it() {
    let app = App::new();
    let deals = app.deals;
    // Whether both names share a trigger is chance, so there are many.
    let ids = app.run(|| deals.insert((0..20).map(|_| deal("new", "won")))).unwrap();
    let titles = |id: &EntityId| {
        let id = id.clone();
        app.watch(move || deals.with_record(&id, |deal| deal.map(|deal| deal["title"].clone())))
    };
    let seen: Vec<_> = ids.iter().map(titles).collect();
    for (at, id) in ids.iter().enumerate() {
        server_names(&app.store, id, &format!("s{at}"));
    }
    app.frame();
    seen.iter().for_each(|seen| drop(taken(seen)));
    let rows = (0..20).map(|at| EntityRow::new(format!("s{at}"), deal("renamed", "won"), 9));
    app.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(9, 9), false);
    app.frame();
    for seen in &seen {
        assert_eq!(taken(seen), [Some(text("renamed"))]);
    }
}

#[test]
fn a_view_that_opens_late_sees_one_state() {
    let app = App::new();
    let deals = app.deals;
    let first = app.run(|| deals.use_view(by_stage));
    let boards = app.watch(move || first.read(board));
    taken(&boards);
    app.store.enqueue_outbox("deals", "a", MutationKind::Patch { patch: set("stage", "won") }).unwrap();
    app.store.delete_raw("deals", "b");
    // Titles were not needed until now, and the change has not been taken in yet.
    let by_title = || ViewSpec { filter: Some(field("title").equals(Formula::from("b"))), ..by_stage() };
    let second = app.run(|| deals.use_view(by_title));
    assert_eq!(app.run(|| second.read(board)).unwrap(), "lead: | won:");
    assert_eq!(app.run(|| first.read(board)).unwrap(), "lead: | won: a c");
    app.frame();
    assert_eq!(taken(&boards), [Some("lead: | won: a c".to_owned())]);
}

#[test]
fn what_happens_while_somebody_reads_happens_afterwards() {
    let app = App::new();
    let (day, group) = app.run(|| (Signal::new(5_i64), Signal::new("stage".to_owned())));
    let tasks = {
        let schema = Schema::new("deals", vec![Field::new("title", FieldType::Text), Field::new("stage", FieldType::Text)]).unwrap();
        let environment = move || Environment { now_ms: day.get(), ..Environment::default() };
        app.run(|| use_collection(&app.store, schema, environment))
    };
    let view = app.run(|| tasks.use_view(move || ViewSpec { groups: vec![Group::new(group.get())], ..ViewSpec::default() }));
    let inner = app.run(|| create_child_scope(app.component).unwrap());
    app.runtime.run(|| in_scope(inner, || tasks.use_view(by_stage)));
    app.frame();

    // The effects run, and a component goes, while the collection is being read.
    app.run(|| {
        tasks.with(|_| {
            day.set(9);
            group.set("title".to_owned());
            app.runtime.flush();
            dispose_scope(inner);
        });
    });
    app.frame();
    assert_eq!(app.run(|| tasks.with(|tasks| tasks.environment().now_ms)), 9);
    assert_eq!(app.run(|| view.read(|view| view.root().groups().len())), Some(3));

    // And a change from elsewhere that arrives in the middle of it.
    app.store.delete_raw("deals", "a");
    app.run(|| tasks.with(|_| app.frame()));
    app.frame();
    assert_eq!(app.run(|| view.read(|view| view.root().len())), Some(2));
}
