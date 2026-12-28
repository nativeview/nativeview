//! What a watch on a table tells about every way in which records come, change and go.

use std::collections::BTreeMap;

use nativeview_query::{
    CommitOutcome, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, FieldOp, ManualClock,
    MutationKind, RealtimeRowPatch, RecordMutation, Shared, SnapshotStamp, TableWatch,
};
use nativeview_test_support::count_allocs;

fn row(value: i64) -> FieldMap {
    FieldMap::from([("v".to_owned(), EntityValue::Int(value))])
}

fn patch(value: i64) -> MutationKind {
    MutationKind::Patch {
        patch: BTreeMap::from([("v".to_owned(), FieldOp::Set(EntityValue::Int(value)))]),
    }
}

fn snapshot(store: &EntityStore, sequence: u64, rows: &[(&str, i64)]) {
    let rows: Vec<EntityRow> = rows.iter().map(|(id, value)| EntityRow::new(*id, row(*value), sequence)).collect();
    assert!(store.apply_table_snapshot("t", rows, SnapshotStamp::new(sequence, sequence), true));
}

/// A store whose table `t` has `a` to `c`, holding 1 to 3.
fn store() -> EntityStore {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    snapshot(&store, 1, &[("a", 1), ("b", 2), ("c", 3)]);
    store
}

fn value(fields: &FieldMap) -> String {
    match fields.get("v") {
        Some(EntityValue::Int(value)) => value.to_string(),
        other => format!("{other:?}"),
    }
}

/// What changed, as `id=value`, or `id gone`.
fn news(watch: &TableWatch) -> String {
    let mut seen = Vec::new();
    watch.visit_changes(&mut |id, fields| {
        seen.push(match fields {
            Some(fields) => format!("{}={}", id.as_str(), value(fields)),
            None => format!("{} gone", id.as_str()),
        });
    });
    seen.join(", ")
}

fn all(watch: &TableWatch) -> String {
    let mut seen = Vec::new();
    watch.visit(&mut |id, fields| seen.push(format!("{}={}", id.as_str(), value(fields))));
    seen.join(", ")
}

fn read(watch: &TableWatch, record: &str, field: &str) -> Option<EntityValue> {
    watch.with_record(&record.into(), |fields| fields?.get(field).cloned())
}

#[test]
fn a_new_watch_sees_everything_once() {
    let store = store();
    let watch = store.watch_table("t");
    assert_eq!((watch.table(), watch.store() == &store), ("t", true));
    assert_eq!(news(&watch), "a=1, b=2, c=3");
    assert_eq!(news(&watch), "");
    assert_eq!(all(&watch), "a=1, b=2, c=3");

    // What happened before its first look is part of everything, also what went.
    let late = store.watch_table("t");
    store.delete_raw("t", "b");
    assert_eq!(news(&late), "a=1, c=3");
    assert_eq!(news(&watch), "b gone");
}

#[test]
fn a_table_can_be_watched_before_it_is_there() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let watch = store.watch_table("t");
    assert_eq!((news(&watch), all(&watch)), (String::new(), String::new()));
    snapshot(&store, 1, &[("a", 1)]);
    assert_eq!(news(&watch), "a=1");
}

#[test]
fn every_way_to_change_a_record_is_seen() {
    let store = store();
    let watch = store.watch_table("t");
    news(&watch);

    // A change that waits for the server, and taking it back.
    let id = store.enqueue_outbox("t", "a", patch(10)).unwrap();
    assert_eq!(news(&watch), "a=10");
    store.undo().unwrap();
    assert_eq!(news(&watch), "a=1");
    store.redo().unwrap();
    assert_eq!(news(&watch), "a=10");
    let queued: Vec<_> = store.with_cache_and_outbox(|_, outbox| outbox.mutations().iter().map(|m| m.id).collect());
    assert_eq!(queued[0], id);
    queued.into_iter().for_each(|id| drop(store.discard_mutation(id)));
    assert_eq!(news(&watch), "a=1");

    // Several at once, and one record more than once.
    let step = [("a", patch(5)), ("b", MutationKind::Delete), ("a", patch(6))];
    let step = step.map(|(id, kind)| RecordMutation::new("t", id, kind));
    store.enqueue_outbox_step(step).unwrap();
    assert_eq!(news(&watch), "a=6, b gone");
    store.undo().unwrap();
    assert_eq!(news(&watch), "a=1, b=2");

    // From an optimistic action.
    let handle = store.apply_optimistic(|tx| {
        tx.insert_fields("t", "tmp:1", row(7));
        tx.delete_raw("t", "c");
    });
    assert_eq!(news(&watch), "c gone, tmp:1=7");
    store.rollback_optimistic(&handle);
    assert_eq!(news(&watch), "c=3, tmp:1 gone");

    // From the server: one record, and all of them.
    let patch = BTreeMap::from([("v".to_owned(), FieldOp::Set(EntityValue::Int(30)))]);
    let event = RealtimeRowPatch::Patch { table: "t".into(), id: "c".into(), patch, sequence: 2 };
    assert!(store.apply_realtime_patch(event));
    assert_eq!(news(&watch), "c=30");
    snapshot(&store, 3, &[("b", 2), ("d", 4)]);
    let told = news(&watch);
    assert!(told.contains("a gone") && told.contains("c gone") && told.contains("d=4"), "{told}");
    assert_eq!(all(&watch), "b=2, d=4");
}

#[test]
fn a_new_record_changes_its_id_when_the_server_names_it() {
    let store = store();
    let watch = store.watch_table("t");
    news(&watch);
    let id = store.enqueue_outbox("t", "tmp:new", MutationKind::Insert { fields: row(4) }).unwrap();
    assert_eq!(news(&watch), "tmp:new=4");
    let outcome = CommitOutcome { server_id: Some("d".into()), server_row: None, stamp: None };
    store.with_cache_and_outbox(|cache, outbox| {
        let token = outbox.begin_dispatch(id, 2_000).unwrap();
        assert!(outbox.commit_mutation(cache, token, outcome));
    });
    assert_eq!(news(&watch), "d=4, tmp:new gone");
    // Whoever still has the old name finds the record.
    assert_eq!(read(&watch, "tmp:new", "v"), Some(EntityValue::Int(4)));

    // The same without the outbox.
    store.apply_optimistic(|tx| {
        tx.insert_fields("t", "tmp:other", row(5));
    });
    news(&watch);
    store.promote_temp_id("t", &"tmp:other".into(), &"e".into());
    assert_eq!(news(&watch), "e=5, tmp:other gone");
}

#[test]
fn signing_out_empties_the_table() {
    let store = store();
    let watch = store.watch_table("t");
    let never_looked = store.watch_table("t");
    news(&watch);
    store.clear();
    assert_eq!(news(&watch), "a gone, b gone, c gone");
    assert_eq!(news(&never_looked), "");
    snapshot(&store, 1, &[("a", 9)]);
    assert_eq!((news(&watch), news(&never_looked)), ("a=9".to_owned(), "a=9".to_owned()));
}

#[test]
fn every_watch_has_its_own_news() {
    let store = store();
    let (one, two, other) = (store.watch_table("t"), store.watch_table("t"), store.watch_table("other"));
    news(&one);
    news(&two);
    store.enqueue_outbox("t", "a", patch(10)).unwrap();
    assert_eq!(news(&one), "a=10");
    store.enqueue_outbox("t", "b", patch(20)).unwrap();
    assert_eq!(news(&one), "b=20");
    assert_eq!(news(&two), "a=10, b=20");
    assert_eq!(news(&other), "");
    drop(one);
    store.enqueue_outbox("t", "c", patch(30)).unwrap();
    assert_eq!(news(&two), "c=30");
}

#[test]
fn a_watched_table_is_not_cleaned_up() {
    let store = store();
    let watch = store.watch_table("t");
    assert_eq!(store.gc_unreferenced(u64::MAX), 0);
    assert_eq!(all(&watch), "a=1, b=2, c=3");
    drop(watch);
    assert_eq!(store.gc_unreferenced(u64::MAX), 3);
}

#[test]
fn one_record_is_read_as_it_is_now() {
    let store = store();
    let watch = store.watch_table("t");
    store.enqueue_outbox("t", "a", patch(10)).unwrap();
    store.enqueue_outbox("t", "b", MutationKind::Delete).unwrap();
    assert_eq!(read(&watch, "a", "v"), Some(EntityValue::Int(10)));
    assert_eq!(read(&watch, "c", "v"), Some(EntityValue::Int(3)));
    assert_eq!(read(&watch, "c", "none"), None);
    assert_eq!(read(&watch, "b", "v"), None);
    assert_eq!(read(&watch, "x", "v"), None);
}

#[test]
fn reading_what_the_server_has_copies_nothing() {
    let store = store();
    let watch = store.watch_table("t");
    news(&watch);
    let a = EntityId::from("a");
    let (sum, allocations) = count_allocs(|| {
        let mut sum = 0;
        watch.visit(&mut |_, fields| {
            if let Some(EntityValue::Int(value)) = fields.get("v") {
                sum += value;
            }
        });
        watch.visit_changes(&mut |_, _| sum += 100);
        sum += watch.with_record(&a, |fields| i64::from(fields.is_some()));
        sum
    });
    assert_eq!((sum, allocations), (7, 0));
}
