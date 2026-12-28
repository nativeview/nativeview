//! Optimistic changes of one record that come from different places: closures of actions, and fields from the outbox.
//! They add up in order, and are seen the same whether the record is read as a type or by its fields.

use std::collections::BTreeMap;

use nativeview_query::{
    CommitOutcome, Entity, EntityCache, EntityId, EntityOptimisticHandle, EntityRecord, EntityRow, EntityStore, EntityValue, FieldMap,
    FieldOp, ManualClock, MutationKind, RealtimeRowPatch, Shared, SnapshotStamp,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Task {
    id: String,
    title: String,
    done: bool,
}

impl Entity for Task {
    const TABLE: &'static str = "tasks";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

impl EntityRecord for Task {
    fn to_fields(&self) -> FieldMap {
        FieldMap::from([
            ("title".to_owned(), EntityValue::Text(self.title.clone())),
            ("done".to_owned(), EntityValue::Bool(self.done)),
        ])
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        Some(Self {
            id: id.as_str().to_owned(),
            title: fields.get("title")?.as_str()?.to_owned(),
            done: fields.get("done")?.as_bool()?,
        })
    }
}

/// A store with the task `a`, which has a field that the type does not know.
fn store() -> EntityStore {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let mut fields = Task { id: "a".into(), title: "Call".into(), done: false }.to_fields();
    fields.insert("color".to_owned(), EntityValue::Text("red".to_owned()));
    assert!(store.apply_table_snapshot("tasks", [EntityRow::new("a", fields, 1)], SnapshotStamp::new(1, 1), true));
    store
}

fn set(field: &str, value: EntityValue) -> MutationKind {
    MutationKind::Patch { patch: BTreeMap::from([(field.to_owned(), FieldOp::Set(value))]) }
}

fn text(value: &str) -> EntityValue {
    EntityValue::Text(value.to_owned())
}

fn finish(store: &EntityStore) -> EntityOptimisticHandle {
    store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("a", |task| task.done = true);
    })
}

/// The task as a type and by its fields, which have to agree: `Call, open, red`.
fn task(store: &EntityStore) -> String {
    let by_type = store.get_record::<Task>("a");
    let row = store.effective_row("tasks", &"a".into());
    let watch = store.watch_table("tasks");
    let watched = watch.with_record(&"a".into(), |fields| fields.cloned());
    assert_eq!(row.as_ref().map(|row| row.fields.clone()), watched);
    let Some(row) = row else {
        assert_eq!(by_type, None);
        return "gone".to_owned();
    };
    let task = Task::from_fields(&row.id, &row.fields).expect("the fields of a task");
    assert_eq!(by_type.as_deref(), Some(&task));
    assert_eq!(store.list_records::<Task>().as_slice(), [Shared::new(task.clone())]);
    let done = if task.done { "done" } else { "open" };
    let color = row.fields.get("color").and_then(EntityValue::as_str).unwrap_or("no color");
    format!("{}, {done}, {color}", task.title)
}

#[test]
fn a_closure_is_seen_in_the_fields() {
    let store = store();
    assert_eq!(task(&store), "Call, open, red");
    let handle = finish(&store);
    assert_eq!(task(&store), "Call, done, red");
    store.rollback_optimistic(&handle);
    assert_eq!(task(&store), "Call, open, red");
}

#[test]
fn a_closure_and_fields_add_up_in_either_order() {
    let first = store();
    let handle = finish(&first);
    first.enqueue_outbox("tasks", "a", set("title", text("Write"))).unwrap();
    assert_eq!(task(&first), "Write, done, red");
    first.rollback_optimistic(&handle);
    assert_eq!(task(&first), "Write, open, red");

    let second = store();
    let id = second.enqueue_outbox("tasks", "a", set("title", text("Write"))).unwrap();
    finish(&second);
    assert_eq!(task(&second), "Write, done, red");
    second.discard_mutation(id);
    assert_eq!(task(&second), "Call, done, red");
}

#[test]
fn the_later_change_of_a_field_counts() {
    let store = store();
    let before = store.enqueue_outbox("tasks", "a", set("done", EntityValue::Bool(false))).unwrap();
    finish(&store);
    assert_eq!(task(&store), "Call, done, red");
    store.enqueue_outbox("tasks", "a", set("done", EntityValue::Bool(false))).unwrap();
    assert_eq!(task(&store), "Call, open, red");
    // Back to what was shown before the last change.
    store.undo().unwrap();
    assert_eq!(task(&store), "Call, done, red");
    store.discard_mutation(before);
    assert_eq!(task(&store), "Call, done, red");
}

#[test]
fn closures_see_what_earlier_changes_left() {
    let store = store();
    let add = |word: &'static str| {
        store.apply_optimistic(|tx| {
            tx.patch_record::<Task>("a", move |task| task.title = format!("{} {word}", task.title));
        })
    };
    let first = add("Ada");
    store.enqueue_outbox("tasks", "a", set("color", text("blue"))).unwrap();
    add("today");
    assert_eq!(task(&store), "Call Ada today, open, blue");
    store.rollback_optimistic(&first);
    assert_eq!(task(&store), "Call today, open, blue");

    // And what the server has changed since.
    let patch = BTreeMap::from([("title".to_owned(), FieldOp::Set(text("Phone")))]);
    let event = RealtimeRowPatch::Patch { table: "tasks".into(), id: "a".into(), patch, sequence: 2 };
    assert!(store.apply_realtime_patch(event));
    assert_eq!(task(&store), "Phone today, open, blue");
}

#[test]
fn a_deleted_record_stays_deleted() {
    let store = store();
    finish(&store);
    store.enqueue_outbox("tasks", "a", MutationKind::Delete).unwrap();
    assert_eq!(task(&store), "gone");
    finish(&store);
    assert_eq!(task(&store), "gone");
    store.undo().unwrap();
    assert_eq!(task(&store), "Call, done, red");
}

#[test]
fn a_field_is_seen_before_the_closures_run_again() {
    let store = store();
    finish(&store);
    store.with_cache_and_outbox(|cache, outbox| {
        let title = |cache: &EntityCache| cache.effective_row("tasks", &"a".into()).unwrap().fields["title"].clone();
        outbox.try_enqueue(cache, "tasks", "a", set("title", text("Write")), 1_000).unwrap();
        assert_eq!(title(cache), text("Write"));
        outbox.try_enqueue(cache, "tasks", "a", set("title", text("Final")), 1_001).unwrap();
        assert_eq!(title(cache), text("Final"));
        outbox.try_enqueue(cache, "tasks", "a", MutationKind::Delete, 1_002).unwrap();
        assert_eq!(cache.effective_row("tasks", &"a".into()), None);
    });
    assert_eq!(task(&store), "gone");
    store.undo().unwrap();
    assert_eq!(task(&store), "Final, done, red");
    store.undo().unwrap();
    assert_eq!(task(&store), "Write, done, red");
    store.undo().unwrap();
    assert_eq!(task(&store), "Call, done, red");
}

#[test]
fn a_record_that_gets_its_name_is_found_by_it() {
    let store = store();
    let new = Task { id: "tmp:b".into(), title: "New".into(), done: false }.to_fields();
    let id = store.enqueue_outbox("tasks", "tmp:b", MutationKind::Insert { fields: new }).unwrap();
    store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("tmp:b", |task| task.done = true);
    });
    store.with_cache_and_outbox(|cache, outbox| {
        let token = outbox.begin_dispatch(id, 2_000).unwrap();
        let outcome = CommitOutcome { server_id: Some("b".into()), server_row: None, stamp: None };
        assert!(outbox.commit_mutation(cache, token, outcome));
        assert_eq!(cache.effective_row("tasks", &"b".into()).unwrap().id.as_str(), "b");
    });
    assert_eq!(store.get_record::<Task>("b").unwrap().id, "b");
}

/// A note leaves out what it does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Note {
    id: String,
    title: String,
    tag: Option<String>,
}

impl Entity for Note {
    const TABLE: &'static str = "notes";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

impl EntityRecord for Note {
    fn to_fields(&self) -> FieldMap {
        let tag = self.tag.iter().map(|tag| ("tag".to_owned(), text(tag)));
        [("title".to_owned(), text(&self.title))].into_iter().chain(tag).collect()
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        Some(Self {
            id: id.as_str().to_owned(),
            title: fields.get("title")?.as_str()?.to_owned(),
            tag: fields.get("tag").and_then(EntityValue::as_str).map(str::to_owned),
        })
    }
}

#[test]
fn a_closure_can_take_a_field_away() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let fields = [("title", "Hi"), ("tag", "urgent"), ("color", "red")].map(|(field, value)| (field.to_owned(), text(value)));
    store.apply_table_snapshot("notes", [EntityRow::new("n", fields.into(), 1)], SnapshotStamp::new(1, 1), true);
    store.apply_optimistic(|tx| {
        tx.patch_record::<Note>("n", |note| note.tag = None);
    });
    let left = |store: &EntityStore| {
        let row = store.effective_row("notes", &"n".into()).unwrap();
        row.fields.keys().cloned().collect::<Vec<_>>().join(" ")
    };
    assert_eq!((left(&store).as_str(), &store.get_record::<Note>("n").unwrap().tag), ("color title", &None));
    store.enqueue_outbox("notes", "n", set("color", text("blue"))).unwrap();
    assert_eq!((left(&store).as_str(), &store.get_record::<Note>("n").unwrap().tag), ("color title", &None));
}

#[test]
fn a_closure_over_a_type_is_seen_in_the_fields_if_they_are_known() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(Task { id: "a".into(), title: "Call".into(), done: false }, 1);
    store.apply_optimistic(|tx| {
        tx.patch::<Task>("a", |task| task.done = true);
    });
    assert_eq!(task(&store), "Call, done, no color");
    store.enqueue_outbox("tasks", "a", set("title", text("Write"))).unwrap();
    assert_eq!(task(&store), "Write, done, no color");
}

#[test]
fn a_record_that_is_put_in_place_of_another_is_seen_as_it_is() {
    let new = || Task { id: "a".into(), title: "Other".into(), done: false };
    for finished_before in [true, false] {
        let store = store();
        if finished_before {
            finish(&store);
        }
        let handle = store.apply_optimistic(|tx| {
            tx.insert_record(new());
        });
        assert_eq!(task(&store), "Other, open, no color");
        finish(&store);
        assert_eq!(task(&store), "Other, done, no color");
        store.rollback_optimistic(&handle);
        assert_eq!(task(&store), "Call, done, red");
    }
    // A type that cannot say its fields has none. It is not the record of before.
    let store = store();
    finish(&store);
    store.apply_optimistic(|tx| {
        tx.insert(new());
    });
    assert_eq!(store.effective_row("tasks", &"a".into()), None);
    assert_eq!(store.get::<Task>("a").unwrap().title, "Other");
}
