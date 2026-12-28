//! EntityStore / EntityCache hardening regressions (recompute dedup, list cache isolation,
//! relational write overlay preservation, dual-payload transitions, deletion watermarks, and
//! zero-alloc empty list reads).

use nativeview_query::{
    EntityCache, EntityId, EntityRecord, EntityRow, EntityStore, EntityValue, FieldOp, ManualClock,
    OptimisticOverlay, OverlayKind, RealtimeRowPatch, Shared, SnapshotStamp, TableSnapshotBatch,
};
use nativeview_test_support::count_allocs;

use crate::{patch, task, Task};

#[test]
fn duplicate_ops_upsert_batch_and_temp_promotion_terminate_cleanly() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(task("t1", "Base", false));

    // 1. Two `tx.patch` ops touching the exact same record in ONE `apply_optimistic` call.
    let h = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t1", |t| {
            t.title = format!("{}+1", t.title);
        })
        .patch::<Task>("t1", |t| {
            t.title = format!("{}+2", t.title);
            t.done = true;
        });
    });
    let t1 = store.get::<Task>("t1").unwrap();
    assert_eq!(t1.title, "Base+1+2");
    assert!(t1.done);

    // 2. `upsert_batch` containing duplicate ID under active patch terminates and rebases on last.
    store.upsert_batch([task("t1", "First", false), task("t1", "Second", false)]);
    let t1_rebased = store.get::<Task>("t1").unwrap();
    assert_eq!(t1_rebased.title, "Second+1+2");
    assert!(t1_rebased.done);
    store.rollback_optimistic(&h);

    // 3. `promote_temp_id` with BOTH `Insert` + `Patch` overlays on `tmp:` terminates cleanly.
    let tmp = EntityId::temp("t9");
    let srv = EntityId::new("srv_9");
    let _h_tmp = store.apply_optimistic(|tx| {
        tx.insert(task(tmp.as_str(), "Draft", false))
            .patch::<Task>(tmp.clone(), |t| {
                t.title = format!("{}+patched", t.title);
                t.done = true;
            });
    });
    store.promote_temp_id("tasks", &tmp, &srv);
    let promoted = store.get::<Task>("srv_9").unwrap();
    assert_eq!(promoted.id, "srv_9");
    assert_eq!(promoted.title, "Draft+patched");
    assert!(promoted.done);
}

#[test]
fn table_typed_does_not_poison_table_records_shared() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![
            EntityRow::new("t1", task("t1", "Alpha", false).to_fields(), 1),
            EntityRow::new("t2", task("t2", "Beta", true).to_fields(), 1),
        ],
        SnapshotStamp::new(1, 1_000),
        true,
    ));

    // Call `list::<Task>()` FIRST on field-backed rows -> non-decoded empty cache entry.
    assert!(store.list::<Task>().is_empty());

    // `list_records::<Task>()` MUST decode all rows instead of hitting the non-decoded cache.
    let records = store.list_records::<Task>();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].title, "Alpha");
    assert_eq!(records[1].title, "Beta");

    // Subsequent `list::<Task>()` sees decoded records cleanly.
    assert_eq!(store.list::<Task>().len(), 2);
}

#[test]
fn relational_server_writes_preserve_typed_overlays_and_prevent_stale_resurrection() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let h_ins = store.apply_optimistic(|tx| {
        tx.insert(task("t1", "OptimisticInsert", true));
    });
    assert_eq!(store.get::<Task>("t1").unwrap().title, "OptimisticInsert");

    // Same-key `apply_realtime_patch(Upsert)` MUST NOT wipe `TypedOverlayKind::Insert`.
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        fields: task("t1", "ServerUpsert", false).to_fields(),
        sequence: 5,
    }));
    assert_eq!(store.get::<Task>("t1").unwrap().title, "OptimisticInsert");

    // `apply_table_snapshot` with `replace_table = true` omitting `"t1"` preserves overlay.
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new("t2", task("t2", "Other", false).to_fields(), 6)],
        SnapshotStamp::new(6, 1_100),
        true,
    ));
    assert_eq!(store.get::<Task>("t1").unwrap().title, "OptimisticInsert");

    // `apply_multi_table_snapshot` also bumps `optimistic_rev` and preserves active overlay.
    assert_eq!(
        store.apply_multi_table_snapshot(
            vec![TableSnapshotBatch {
                table: "tasks".into(),
                rows: vec![EntityRow::new(
                    "t2",
                    task("t2", "Multi", false).to_fields(),
                    7,
                )],
                replace_table: true,
            }],
            SnapshotStamp::new(7, 1_150),
        ),
        1
    );
    assert_eq!(store.get::<Task>("t1").unwrap().title, "OptimisticInsert");
    store.rollback_optimistic(&h_ins);
    assert!(store.get::<Task>("t1").is_none());

    // `commit_mutation_batch` bumps `optimistic_rev` so pre-commit typed data cannot resurrect.
    let mut cache = EntityCache::new();
    cache.upsert_record(task("t3", "ServerV1", false), 1);
    let mid = nativeview_query::next_mutation_id();
    cache.push_overlay(OptimisticOverlay {
        mutation_id: mid,
        owner_tag: 1,
        table: "tasks".into(),
        id: EntityId::new("t3"),
        kind: OverlayKind::Patch(patch(&[(
            "title",
            FieldOp::Set(EntityValue::Text("OptField".into())),
        )])),
    });
    assert!(cache.commit_mutation_batch(
        mid,
        "tasks",
        &EntityId::new("t3"),
        &EntityId::new("t3"),
        EntityRow::new("t3", task("t3", "ServerV2", true).to_fields(), 2),
        Some(SnapshotStamp::new(2, 1_200)),
    ));
    let committed = cache.get_record_shared::<Task>("t3").unwrap();
    assert_eq!(committed.title, "ServerV2");
    assert!(committed.done);
}

#[test]
fn dual_payload_patch_record_realtime_rebase_field_invalidation_and_upsert_record() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new(
            "t1",
            task("t1", "SnapV1", false).to_fields(),
            1,
        )],
        SnapshotStamp::new(1, 1_000),
        true,
    ));

    // 1. `patch_record` over `apply_table_snapshot` row -> `get_record` + `RealtimeRowPatch::Patch` rebase.
    let h = store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("t1", |t| {
            t.done = true;
        });
    });
    let patched = store.get_record::<Task>("t1").unwrap();
    assert_eq!(patched.title, "SnapV1");
    assert!(patched.done);

    assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("SnapV2".into())))]),
        sequence: 2,
    }));
    let rebased = store.get_record::<Task>("t1").unwrap();
    assert_eq!(rebased.title, "SnapV2");
    assert!(rebased.done);

    // 2. Field overlay stacked AFTER typed patch invalidates stale typed data.
    let h_field = store.apply_optimistic(|tx| {
        tx.patch_fields(
            "tasks",
            "t1",
            patch(&[("title", FieldOp::Set(EntityValue::Text("FieldOverride".into())))]),
        );
    });
    assert_eq!(store.get_record::<Task>("t1").unwrap().title, "FieldOverride");
    store.rollback_optimistic(&h_field);
    let after_field_rb = store.get_record::<Task>("t1").unwrap();
    assert_eq!(after_field_rb.title, "SnapV2");
    assert!(after_field_rb.done);

    store.rollback_optimistic(&h);
    let final_rec = store.get_record::<Task>("t1").unwrap();
    assert_eq!(final_rec.title, "SnapV2");
    assert!(!final_rec.done);

    // 3. `upsert_record` supports BOTH 0-alloc warm `get_record` AND `RealtimeRowPatch::Patch`.
    store.upsert_record(task("t9", "Dual", false), 10);
    let (_, pos) = count_allocs(|| {
        let _probe = String::from("probe");
    });
    assert!(pos > 0);
    let (_, warm_allocs) = count_allocs(|| {
        let r = store.get_record::<Task>("t9").unwrap();
        assert_eq!(r.title, "Dual");
    });
    assert_eq!(warm_allocs, 0, "upsert_record must enable 0-alloc warm get_record");
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t9"),
        patch: patch(&[("done", FieldOp::Set(EntityValue::Bool(true)))]),
        sequence: 11,
    }));
    assert!(store.get_record::<Task>("t9").unwrap().done);
}

#[test]
fn delete_record_records_deletion_watermark_and_empty_list_is_zero_alloc() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(task("t1", "Live", false), 10);
    store.delete::<Task>("t1");
    assert!(store.get_record::<Task>("t1").is_none());

    // Stale lower-version AND equal-version realtime upserts MUST NOT resurrect `"t1"`.
    assert!(!store.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        fields: task("t1", "Stale5", false).to_fields(),
        sequence: 5,
    }));
    assert!(!store.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        fields: task("t1", "Stale10", false).to_fields(),
        sequence: 10,
    }));
    assert!(store.get_record::<Task>("t1").is_none());

    // Newer sequence (> 10) IS accepted cleanly.
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        fields: task("t1", "Reborn11", false).to_fields(),
        sequence: 11,
    }));
    assert_eq!(store.get_record::<Task>("t1").unwrap().title, "Reborn11");

    // Empty-table `list()` and `list_records()` allocate ZERO bytes on warm reads.
    let empty_store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert!(empty_store.list::<Task>().is_empty());
    assert!(empty_store.list_records::<Task>().is_empty());
    let (_, empty_allocs) = count_allocs(|| {
        assert!(empty_store.list::<Task>().is_empty());
        assert!(empty_store.list_records::<Task>().is_empty());
    });
    assert_eq!(empty_allocs, 0);
}
