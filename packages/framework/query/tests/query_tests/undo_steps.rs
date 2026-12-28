//! Changes that are undone and redone together, and get into the outbox together or not at all.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_query::{
    CommitOutcome, ConflictPolicy, EntityCache, EntityId, EntityStore, EntityValue, FieldMap, FieldOp, ManualClock,
    MemoryOutboxLock, MemoryPersister, MutationId, MutationKind, MutationQueue, OutboxError, OutboxFailureKind, OutboxLock,
    QueryPersister, RecordMutation, Shared, TableSnapshotBatch, EntityRow, SnapshotStamp, MAX_OUTBOX_BYTES,
};

fn row(value: i64) -> FieldMap {
    FieldMap::from([("v".to_owned(), EntityValue::Int(value))])
}

fn insert(id: &str, value: i64) -> RecordMutation {
    RecordMutation::new("t", id, MutationKind::Insert { fields: row(value) })
}

fn set(id: &str, value: i64) -> RecordMutation {
    let patch = BTreeMap::from([("v".to_owned(), FieldOp::Set(EntityValue::Int(value)))]);
    RecordMutation::new("t", id, MutationKind::Patch { patch })
}

fn delete(id: &str) -> RecordMutation {
    RecordMutation::new("t", id, MutationKind::Delete)
}

/// A queue and cache whose server has `a` to `c`, holding 1 to 3.
fn three_records() -> (MutationQueue, EntityCache) {
    let mut cache = EntityCache::new();
    cache.apply_multi_table_snapshot(
        vec![TableSnapshotBatch {
            table: "t".into(),
            rows: vec![
                EntityRow::new("a", row(1), 1),
                EntityRow::new("b", row(2), 1),
                EntityRow::new("c", row(3), 1),
            ],
            replace_table: true,
        }],
        SnapshotStamp::new(1, 1),
    );
    (MutationQueue::with_client_id(7), cache)
}

/// The records there are, as `id=value`.
fn records(cache: &EntityCache) -> String {
    let rows = cache.effective_table("t");
    let shown = rows.iter().map(|row| match row.fields.get("v") {
        Some(EntityValue::Int(value)) => format!("{}={value}", row.id.as_str()),
        other => format!("{}={other:?}", row.id.as_str()),
    });
    shown.collect::<Vec<_>>().join(" ")
}

fn commit(queue: &mut MutationQueue, cache: &mut EntityCache, id: MutationId, server_id: Option<&str>) {
    let token = queue.begin_dispatch(id, 1_000).expect("ready to be sent");
    let server_id = server_id.map(EntityId::from);
    let outcome = CommitOutcome { server_id, server_row: None, stamp: None };
    assert!(queue.commit_mutation(cache, token, outcome));
}

#[test]
fn changes_of_a_step_are_undone_and_redone_together() {
    let (mut queue, mut cache) = three_records();
    let ids = queue
        .try_enqueue_step(&mut cache, [set("a", 10), delete("b"), insert("d", 40)], 1)
        .unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(ids, queue.mutations().iter().map(|m| m.id).collect::<Vec<_>>());
    assert_eq!(records(&cache), "a=10 c=3 d=40");

    assert_eq!(queue.try_undo(&mut cache, 2).unwrap().len(), 3);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
    assert!(!queue.can_undo() && queue.can_redo());
    assert_eq!(queue.try_undo(&mut cache, 3), Ok(Vec::new()));

    assert_eq!(queue.try_redo(&mut cache, 4).unwrap().len(), 3);
    assert_eq!(records(&cache), "a=10 c=3 d=40");
    assert!(queue.can_undo() && !queue.can_redo());
    assert_eq!(queue.try_redo(&mut cache, 5), Ok(Vec::new()));

    // Every change is sent under a key of its own.
    let keys: std::collections::BTreeSet<u64> = queue.mutations().iter().map(|m| m.idempotency_key).collect();
    assert_eq!(keys.len(), 9);
}

#[test]
fn later_changes_of_a_step_see_the_earlier_ones() {
    let steps: [(&[RecordMutation], &str); 6] = [
        (&[set("a", 10), set("a", 11), set("a", 12)], "a=12 b=2 c=3"),
        (&[insert("d", 4), set("d", 5)], "a=1 b=2 c=3 d=5"),
        (&[set("a", 10), delete("a")], "b=2 c=3"),
        (&[delete("a"), insert("a", 9)], "a=9 b=2 c=3"),
        (&[insert("d", 4), delete("d")], "a=1 b=2 c=3"),
        (&[delete("a"), set("a", 9)], "b=2 c=3"),
    ];
    for (step, after) in steps {
        let (mut queue, mut cache) = three_records();
        queue.try_enqueue_step(&mut cache, step.iter().cloned(), 1).unwrap();
        assert_eq!(records(&cache), after, "{step:?}");
        queue.try_undo(&mut cache, 2).unwrap();
        assert_eq!(records(&cache), "a=1 b=2 c=3", "undone: {step:?}");
        queue.try_redo(&mut cache, 3).unwrap();
        assert_eq!(records(&cache), after, "redone: {step:?}");
        queue.try_undo(&mut cache, 4).unwrap();
        assert_eq!(records(&cache), "a=1 b=2 c=3", "undone again: {step:?}");
    }
}

#[test]
fn undoing_an_insert_over_a_record_brings_the_record_back() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [insert("a", 9)], 1).unwrap();
    assert_eq!(records(&cache), "a=9 b=2 c=3");
    queue.try_undo(&mut cache, 2).unwrap();
    assert_eq!(records(&cache), "a=1 b=2 c=3");
}

#[test]
fn a_step_gets_in_completely_or_not_at_all() {
    let (mut queue, mut cache) = three_records();
    queue = queue.with_max_queue_len(4);
    queue.try_enqueue_step(&mut cache, [set("a", 10)], 1).unwrap();
    queue.try_enqueue_step(&mut cache, [set("b", 20)], 2).unwrap();
    queue.try_undo(&mut cache, 3).unwrap();
    let before = (records(&cache), queue.mutations().to_vec());

    let full = Err(OutboxError::QueueFull { max_len: 4 });
    assert_eq!(queue.try_enqueue_step(&mut cache, [set("a", 11), set("c", 30)], 4), full);
    assert_eq!((records(&cache), queue.mutations().to_vec()), before);
    assert!(queue.can_redo(), "what can be redone is only forgotten when something new gets in");

    // Exactly what fits.
    assert_eq!(queue.try_redo(&mut cache, 5).unwrap().len(), 1);
    assert_eq!(records(&cache), "a=10 b=20 c=3");
    let full = Err(OutboxError::QueueFull { max_len: 4 });
    assert_eq!(queue.try_undo(&mut cache, 6), full);
    assert!(queue.can_undo() && !queue.can_redo());
}

#[test]
fn a_step_that_is_too_big_to_save_changes_nothing() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [set("a", 10)], 1).unwrap();
    queue.try_undo(&mut cache, 2).unwrap();
    let before = (records(&cache), queue.mutations().to_vec());

    // Each of them would fit, all of them do not.
    let text = "x".repeat(MAX_OUTBOX_BYTES / 6);
    let big = |id: &str| {
        let patch = BTreeMap::from([("v".to_owned(), FieldOp::Set(EntityValue::Text(text.clone())))]);
        RecordMutation::new("t", id, MutationKind::Patch { patch })
    };
    let step = [big("a"), big("b"), big("c")];
    assert!(matches!(queue.try_enqueue_step(&mut cache, step, 3), Err(OutboxError::Persist(_))));
    assert_eq!((records(&cache), queue.mutations().to_vec()), before);
    assert!(queue.can_redo() && !queue.can_undo());

    assert!(queue.try_enqueue_step(&mut cache, [big("a")], 4).is_ok());
    assert!(queue.can_undo() && !queue.can_redo());
}

#[test]
fn a_step_without_changes_is_none() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [set("a", 10)], 1).unwrap();
    queue.try_undo(&mut cache, 2).unwrap();
    assert_eq!(queue.try_enqueue_step(&mut cache, [], 3), Ok(Vec::new()));
    assert!(queue.can_redo(), "nothing happened, so there still is something to redo");
    assert!(!queue.can_undo());

    // Deleting what is not there is sent, but there is nothing to take back.
    assert_eq!(queue.try_enqueue_step(&mut cache, [delete("x")], 4).unwrap().len(), 1);
    assert!(queue.can_redo() && !queue.can_undo());
    queue.try_enqueue_step(&mut cache, [delete("x"), set("a", 5)], 5).unwrap();
    assert_eq!(queue.try_undo(&mut cache, 6).unwrap().len(), 1);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
}

#[test]
fn the_history_counts_steps_and_not_changes() {
    let (mut queue, mut cache) = three_records();
    queue = queue.with_max_undo_depth(2);
    for value in [10, 20, 30] {
        queue.try_enqueue_step(&mut cache, [set("a", value), set("b", value), set("c", value)], 1).unwrap();
    }
    assert_eq!(records(&cache), "a=30 b=30 c=30");
    queue.try_undo(&mut cache, 2).unwrap();
    assert_eq!(records(&cache), "a=20 b=20 c=20");
    queue.try_undo(&mut cache, 3).unwrap();
    assert_eq!(records(&cache), "a=10 b=10 c=10");
    assert!(!queue.can_undo(), "the first step is too long ago");
}

#[test]
fn a_discarded_change_leaves_its_step() {
    let (mut queue, mut cache) = three_records();
    let ids = queue.try_enqueue_step(&mut cache, [set("a", 10), set("b", 20), set("c", 30)], 1).unwrap();
    assert_eq!(queue.discard(&mut cache, ids[1]), [ids[1]]);
    assert_eq!(records(&cache), "a=10 b=2 c=30");
    assert_eq!(queue.try_undo(&mut cache, 2).unwrap().len(), 2);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
    assert_eq!(queue.try_redo(&mut cache, 3).unwrap().len(), 2);
    assert_eq!(records(&cache), "a=10 b=2 c=30");

    // Without its last change there is no step left.
    let (mut queue, mut cache) = three_records();
    let ids = queue.try_enqueue_step(&mut cache, [set("a", 10), set("b", 20)], 1).unwrap();
    ids.into_iter().for_each(|id| drop(queue.discard(&mut cache, id)));
    assert!(!queue.can_undo());
    assert_eq!(queue.try_undo(&mut cache, 2), Ok(Vec::new()));
}

#[test]
fn new_records_keep_their_step_when_the_server_names_them() {
    let (mut queue, mut cache) = three_records();
    let child = |parent: &str| {
        let fields = FieldMap::from([
            ("v".to_owned(), EntityValue::Int(5)),
            ("parent".to_owned(), EntityValue::Ref(EntityId::from(parent))),
        ]);
        RecordMutation::new("t", "tmp:child", MutationKind::Insert { fields })
    };
    let ids = queue.try_enqueue_step(&mut cache, [insert("tmp:parent", 4), child("tmp:parent")], 1).unwrap();
    commit(&mut queue, &mut cache, ids[0], Some("p"));
    commit(&mut queue, &mut cache, ids[1], Some("q"));
    assert!(queue.is_empty());
    assert_eq!(records(&cache), "a=1 b=2 c=3 p=4 q=5");

    // What refers to a record goes before the record, and comes after it.
    queue.try_undo(&mut cache, 2_000).unwrap();
    let order = |queue: &MutationQueue| queue.mutations().iter().map(|m| m.record_id.0.clone()).collect::<Vec<_>>();
    assert_eq!(order(&queue), ["q", "p"]);
    assert_eq!(records(&cache), "a=1 b=2 c=3");

    // The old names still work in new changes.
    let (mut queue, mut cache) = three_records();
    let ids = queue.try_enqueue_step(&mut cache, [insert("tmp:parent", 4)], 1).unwrap();
    commit(&mut queue, &mut cache, ids[0], Some("p"));
    queue.try_enqueue_step(&mut cache, [set("tmp:parent", 6), child("tmp:parent")], 2).unwrap();
    assert_eq!(order(&queue), ["p", "tmp:child"]);
    let parent = cache.effective_row("t", &"tmp:child".into()).unwrap().fields["parent"].clone();
    assert_eq!(parent, EntityValue::Ref("p".into()));
}

#[test]
fn steps_survive_a_restart() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [set("a", 10), set("b", 20)], 1).unwrap();
    queue.try_enqueue_step(&mut cache, [set("a", 11), set("c", 30)], 2).unwrap();
    queue.try_undo(&mut cache, 3).unwrap();

    let (persister, lock) = (MemoryPersister::new(), MemoryOutboxLock::new());
    let lease = lock.try_acquire("steps", "one", 100, 4).unwrap();
    queue.persist_fenced(&persister, "steps", &lock, &lease, 5).unwrap();
    assert!(persister.load("steps").unwrap().is_some());

    let (_, mut cache) = three_records();
    let (mut queue, _) = MutationQueue::adopt(&persister, "steps", &lock, "two", 100, 1_000, &mut cache)
        .unwrap()
        .unwrap();
    assert_eq!(records(&cache), "a=10 b=20 c=3");
    assert_eq!(queue.try_redo(&mut cache, 1_001).unwrap().len(), 2);
    assert_eq!(records(&cache), "a=11 b=20 c=30");
    queue.try_undo(&mut cache, 1_002).unwrap();
    assert_eq!(queue.try_undo(&mut cache, 1_003).unwrap().len(), 2);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
}

#[test]
fn new_records_never_get_an_id_twice() {
    let (mut queue, mut cache) = three_records();
    let mut ids = vec![queue.new_temp_id(), queue.new_temp_id()];
    let new = insert(ids[0].as_str(), 4);
    let id = queue.try_enqueue_step(&mut cache, [new], 1).unwrap()[0];
    ids.push(queue.new_temp_id());
    commit(&mut queue, &mut cache, id, Some("d"));

    // After a restart the old name still means the record that got another one.
    let (persister, lock) = (MemoryPersister::new(), MemoryOutboxLock::new());
    let lease = lock.try_acquire("ids", "one", 100, 4).unwrap();
    queue.persist_fenced(&persister, "ids", &lock, &lease, 5).unwrap();
    let (mut queue, _) = MutationQueue::adopt(&persister, "ids", &lock, "two", 100, 1_000, &mut cache)
        .unwrap()
        .unwrap();
    ids.push(queue.new_temp_id());
    assert!(ids.iter().all(EntityId::is_temp));
    assert_eq!(ids.iter().collect::<std::collections::BTreeSet<_>>().len(), 4, "{ids:?}");
    assert_eq!(queue.resolve_id(&ids[0]).as_str(), "d");
    // Another client makes others.
    assert!(!ids.contains(&MutationQueue::with_client_id(8).new_temp_id()));
}

#[test]
fn a_step_tells_everyone_once() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let calls = Arc::new(AtomicUsize::new(0));
    let (told, woken) = (Arc::clone(&calls), Arc::new(AtomicUsize::new(0)));
    let _table = store.subscribe_table("t", Some(Shared::new(move |_: &str| {
        told.fetch_add(1, Ordering::Relaxed);
    })));
    let wakes = Arc::clone(&woken);
    store.set_wake_callback(Shared::new(move || {
        wakes.fetch_add(1, Ordering::Relaxed);
    }));
    let count = || (calls.swap(0, Ordering::Relaxed), woken.swap(0, Ordering::Relaxed));

    let ids = store.enqueue_outbox_step([insert("a", 1), insert("b", 2), set("a", 3)]).unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(count(), (1, 1));
    assert_eq!(store.undo().unwrap().len(), 3);
    assert_eq!(count(), (1, 1));
    assert_eq!(store.redo().unwrap().len(), 3);
    assert_eq!(count(), (1, 1));
    assert_eq!(store.effective_table("t").len(), 2);

    // Nothing to do, nothing to tell.
    assert_eq!(store.enqueue_outbox_step([]), Ok(Vec::new()));
    assert_eq!(store.redo(), Ok(Vec::new()));
    assert_eq!(count(), (0, 0));
}

#[test]
fn a_discarded_change_hands_down_what_it_found() {
    // The steps, the change that is discarded, what there is then, and after everything is undone.
    let cases: [(&[&[RecordMutation]], usize, &str); 8] = [
        (&[&[set("a", 10), set("a", 20)]], 0, "a=20 b=2 c=3"),
        (&[&[set("a", 10), set("a", 20)]], 1, "a=10 b=2 c=3"),
        (&[&[set("a", 10)], &[set("b", 5)], &[set("a", 20)], &[set("a", 30)]], 0, "a=30 b=5 c=3"),
        (&[&[insert("a", 10), delete("a")]], 0, "b=2 c=3"),
        (&[&[delete("a"), insert("a", 9)]], 0, "a=9 b=2 c=3"),
        (&[&[set("a", 10), delete("a")]], 0, "b=2 c=3"),
        (&[&[set("a", 10), insert("a", 9)]], 0, "a=9 b=2 c=3"),
        (&[&[delete("a")], &[insert("a", 9)], &[set("a", 8)]], 1, "b=2 c=3"),
    ];
    for (steps, gone, after) in cases {
        let (mut queue, mut cache) = three_records();
        for step in steps {
            queue.try_enqueue_step(&mut cache, step.iter().cloned(), 1).unwrap();
        }
        let id = queue.mutations()[gone].id;
        queue.discard(&mut cache, id);
        assert_eq!(records(&cache), after, "{steps:?}");
        while !queue.try_undo(&mut cache, 2).unwrap().is_empty() {}
        assert_eq!(records(&cache), "a=1 b=2 c=3", "undone: {steps:?}");
        while !queue.try_redo(&mut cache, 3).unwrap().is_empty() {}
        assert_eq!(records(&cache), after, "redone: {steps:?}");
        while !queue.try_undo(&mut cache, 4).unwrap().is_empty() {}
        assert_eq!(records(&cache), "a=1 b=2 c=3", "undone again: {steps:?}");
    }
}

#[test]
fn only_the_fields_of_a_discarded_change_are_handed_down() {
    let patch = |fields: &[(&str, i64)]| {
        let set = |(field, value): &(&str, i64)| ((*field).to_owned(), FieldOp::Set(EntityValue::Int(*value)));
        RecordMutation::new("t", "a", MutationKind::Patch { patch: fields.iter().map(set).collect() })
    };
    let (mut queue, mut cache) = three_records();
    let mut change = |queue: &mut MutationQueue, fields: &[(&str, i64)]| {
        queue.try_enqueue_step(&mut cache, [patch(fields)], 1).unwrap()[0]
    };
    let gone = change(&mut queue, &[("v", 10), ("w", 10)]);
    change(&mut queue, &[("v", 20)]);
    change(&mut queue, &[("v", 30), ("w", 30), ("x", 30)]);
    queue.discard(&mut cache, gone);
    let shown = |cache: &EntityCache| {
        let row = cache.effective_row("t", &"a".into()).unwrap();
        ["v", "w", "x"].map(|field| match row.fields.get(field) {
            Some(EntityValue::Int(value)) => *value,
            _ => 0,
        })
    };
    assert_eq!(shown(&cache), [30, 30, 30]);
    queue.try_undo(&mut cache, 2).unwrap();
    assert_eq!(shown(&cache), [20, 0, 0]);
    queue.try_undo(&mut cache, 3).unwrap();
    assert_eq!(shown(&cache), [1, 0, 0]);
    assert!(!queue.can_undo());
}

#[test]
fn an_undo_that_failed_can_be_done_again() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [set("a", 10), set("b", 20)], 1).unwrap();
    // The server takes back `a`, but refuses to take back `b`.
    let undone = queue.try_undo(&mut cache, 2).unwrap();
    let b = queue.mutations().iter().find(|m| undone.contains(&m.id) && m.record_id.as_str() == "b").unwrap().id;
    queue.discard(&mut cache, b);
    assert_eq!(records(&cache), "a=1 b=20 c=3");
    assert!(queue.can_undo() && queue.can_redo());
    assert_eq!(queue.try_undo(&mut cache, 3).unwrap().len(), 1);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
    assert!(!queue.can_undo());

    // The same for a redo.
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [set("a", 10)], 1).unwrap();
    queue.try_undo(&mut cache, 2).unwrap();
    let redone = queue.try_redo(&mut cache, 3).unwrap();
    queue.discard(&mut cache, redone[0]);
    assert_eq!(records(&cache), "a=1 b=2 c=3");
    assert!(!queue.can_undo() && queue.can_redo());
    queue.try_redo(&mut cache, 4).unwrap();
    assert_eq!(records(&cache), "a=10 b=2 c=3");
}

#[test]
fn a_change_of_nothing_leaves_nothing_to_undo() {
    let (mut queue, mut cache) = three_records();
    queue.try_enqueue_step(&mut cache, [delete("a"), set("a", 9)], 1).unwrap();
    let undone = queue.try_undo(&mut cache, 2).unwrap();
    assert_eq!(undone.len(), 1, "what restores the record does not wait for a change the server refuses");
    assert_eq!(records(&cache), "a=1 b=2 c=3");

    let (mut queue, mut cache) = three_records();
    queue.try_enqueue(&mut cache, "t", "missing", set("missing", 9).kind, 1).unwrap();
    assert!(!queue.can_undo());
}

#[test]
fn a_change_that_was_merged_is_redone_as_merged() {
    let two = |v: i64, w: i64| {
        FieldMap::from([("v".to_owned(), EntityValue::Int(v)), ("w".to_owned(), EntityValue::Int(w))])
    };
    let (mut queue, mut cache) = (MutationQueue::with_client_id(7), EntityCache::new());
    cache.apply_table_snapshot("t", [EntityRow::new("a", two(1, 1), 1)], SnapshotStamp::new(1, 1), true);
    let patch = two(10, 20).into_iter().map(|(field, value)| (field, FieldOp::Set(value))).collect();
    let id = queue.try_enqueue(&mut cache, "t", "a", MutationKind::Patch { patch }, 1).unwrap();
    let token = queue.begin_dispatch(id, 2).unwrap();
    // It is undone before the server says that somebody else has changed `w`.
    queue.try_undo(&mut cache, 3).unwrap();
    let theirs = EntityRow::new("a", two(1, 99), 2);
    let merge = ConflictPolicy::Merge { prefer_mine_on_overlap: false };
    queue.resolve_conflict(&mut cache, token, theirs, SnapshotStamp::new(2, 2), merge).unwrap();
    queue.try_redo(&mut cache, 4).unwrap();
    let MutationKind::Patch { patch } = &queue.mutations().last().unwrap().kind else { panic!("a patch") };
    assert_eq!(patch.keys().collect::<Vec<_>>(), ["v"]);
}

#[test]
fn the_size_of_the_outbox_is_still_known_after_all_that_changes_it() {
    // Whatever happened before: what fits is taken, and what is taken can be saved.
    let long = |id: &str, bytes: usize| {
        let fields = FieldMap::from([("v".to_owned(), EntityValue::Text("x".repeat(bytes)))]);
        RecordMutation::new("t", id, MutationKind::Insert { fields })
    };
    let (mut queue, mut cache) = three_records();
    let part = MAX_OUTBOX_BYTES / 10;
    // Two of them: in the queue, and in the history.
    let mut ids = Vec::new();
    for at in 0..4 {
        ids.extend(queue.try_enqueue_step(&mut cache, [long(&format!("tmp:{at}"), part)], 1).unwrap());
    }
    assert!(queue.try_enqueue_step(&mut cache, [long("tmp:big", part)], 1).is_err());
    let name = "n".repeat(part / 2);
    commit(&mut queue, &mut cache, ids[0], Some(&name));
    let reason = "r".repeat(part / 2);
    let token = queue.begin_dispatch(ids[1], 1_000).unwrap();
    assert!(queue.mark_failed(token, OutboxFailureKind::Terminal { reason }, 1_000));
    // Until it is full, every change that is taken leaves an outbox that can be saved.
    let (persister, lock) = (MemoryPersister::new(), MemoryOutboxLock::new());
    let lease = lock.try_acquire("size", "one", 100, 4).unwrap();
    let mut taken = 0;
    while queue.try_enqueue_step(&mut cache, [long(&format!("tmp:more{taken}"), part / 20)], 1).is_ok() {
        taken += 1;
        queue.persist_fenced(&persister, "size", &lock, &lease, 5).unwrap();
        assert!(taken < 100);
    }
    assert!(taken > 0);
}
