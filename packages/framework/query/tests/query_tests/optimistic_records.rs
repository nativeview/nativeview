//! Optimistic changes of one record that come from different places: closures of actions, and fields from the outbox.
//! They add up in order, and are seen the same whether the record is read as a type or by its fields.

use std::collections::BTreeMap;

use nativeview_query::{
    Entity, EntityId, EntityOptimisticHandle, EntityRecord, EntityRow, EntityStore, EntityValue, FieldMap,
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
