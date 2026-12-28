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
        kind: OverlayKind::Patch {
            patch: patch(&[(
                "title",
                FieldOp::Set(EntityValue::Text("OptField".into())),
            )]),
        },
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

#[test]
fn patch_server_isolates_sibling_overlays_rebases_and_preserves_rollback() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(task("t1", "v0", false));

    // Mutation M1 pushes an in-flight optimistic overlay setting `title = "local_edit"`.
    let m1 = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t1", |t| {
            t.title = "local_edit".into();
        });
    });
    assert_eq!(store.get::<Task>("t1").unwrap().title, "local_edit");
    assert_eq!(store.get_server::<Task>("t1").unwrap().title, "v0");

    // Partial server settlement updates ONLY server truth (`done = true`) while M1 is in flight.
    assert!(store.patch_server::<Task>("t1", |t| {
        t.done = true;
    }));

    // Server baseline MUST NOT have baked `"local_edit"` into server truth.
    let srv = store.get_server::<Task>("t1").unwrap();
    assert_eq!(srv.title, "v0");
    assert!(srv.done);

    // Effective read and list MUST rebase M1 cleanly onto the updated server baseline.
    let eff = store.get::<Task>("t1").unwrap();
    assert_eq!(eff.title, "local_edit");
    assert!(eff.done);
    let listed = store.list::<Task>();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "local_edit");
    assert!(listed[0].done);

    // Rolling back M1 reveals the patched server baseline (`title == "v0", done == true`).
    store.rollback_optimistic(&m1);
    let after_rb = store.get::<Task>("t1").unwrap();
    assert_eq!(after_rb.title, "v0");
    assert!(after_rb.done);
    let srv_after_rb = store.get_server::<Task>("t1").unwrap();
    assert_eq!(srv_after_rb.title, "v0");
    assert!(srv_after_rb.done);

    // FnOnce closure moving an owned value works cleanly, and optimistic delete stays suppressed
    // until rolled back.
    let del_m = store.apply_optimistic(|tx| {
        tx.delete::<Task>("t1");
    });
    assert!(store.get::<Task>("t1").is_none());
    let owned_title = String::from("settled_title");
    assert!(store.patch_server::<Task>("t1", move |t| {
        t.title = owned_title;
    }));
    assert_eq!(store.get_server::<Task>("t1").unwrap().title, "settled_title");
    assert!(store.get::<Task>("t1").is_none());
    store.rollback_optimistic(&del_m);
    assert_eq!(store.get::<Task>("t1").unwrap().title, "settled_title");

    // Optimistic-only insert, deleted tombstone, and missing record all return `None` / `false`
    // without invoking `f`.
    let _opt_only = store.apply_optimistic(|tx| {
        tx.insert(task("tmp:opt_only", "Draft", false));
    });
    assert!(store.get_server::<Task>("tmp:opt_only").is_none());
    let mut called = false;
    assert!(!store.patch_server::<Task>("tmp:opt_only", |_| {
        called = true;
    }));
    assert!(!called);

    store.delete::<Task>("t1");
    assert!(store.get_server::<Task>("t1").is_none());
    assert!(!store.patch_server::<Task>("t1", |_| {
        called = true;
    }));
    assert!(!store.patch_server::<Task>("missing", |_| {
        called = true;
    }));
    assert!(!called);
}

#[test]
fn patch_server_runs_closure_outside_lock_and_guards_concurrent_writes() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(task("t1", "v0", false));
    let m1 = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t1", |t| {
            t.title = "overlay".into();
        });
    });

    // 1. Re-entrant reads (`store.get` + `store.get_server`) inside `patch_server` MUST NOT
    // deadlock or panic (`f` executes strictly outside `CacheLock`).
    let mut observed_effective = String::new();
    let mut observed_server = String::new();
    assert!(store.patch_server::<Task>("t1", |t| {
        observed_effective = store.get::<Task>("t1").unwrap().title.clone();
        observed_server = store.get_server::<Task>("t1").unwrap().title.clone();
        t.done = true;
    }));
    assert_eq!(observed_effective, "overlay");
    assert_eq!(observed_server, "v0");
    assert!(store.get_server::<Task>("t1").unwrap().done);
    assert_eq!(store.get::<Task>("t1").unwrap().title, "overlay");
    assert!(store.get::<Task>("t1").unwrap().done);
    store.rollback_optimistic(&m1);

    // 2. Concurrent optimistic overlay pushed during `f` still commits and rebases cleanly.
    let mut concurrent_overlay = None;
    assert!(store.patch_server::<Task>("t1", |t| {
        concurrent_overlay = Some(store.apply_optimistic(|tx| {
            tx.patch::<Task>("t1", |inner| {
                inner.title = "pushed_during_f".into();
            });
        }));
        t.project_id = "p_rebased".into();
    }));
    let eff = store.get::<Task>("t1").unwrap();
    assert_eq!(eff.title, "pushed_during_f");
    assert_eq!(eff.project_id, "p_rebased");
    assert_eq!(store.get_server::<Task>("t1").unwrap().title, "v0");
    store.rollback_optimistic(concurrent_overlay.as_ref().unwrap());

    // 3. Concurrent server upsert during `f` is NOT clobbered by stale `patch_server` commit.
    assert!(!store.patch_server::<Task>("t1", |t| {
        store.upsert(task("t1", "newer_server", false));
        t.done = true;
    }));
    let after_upsert = store.get_server::<Task>("t1").unwrap();
    assert_eq!(after_upsert.title, "newer_server");
    assert!(!after_upsert.done);

    // 4. Concurrent server delete during `f` is NOT resurrected by stale `patch_server` commit.
    assert!(!store.patch_server::<Task>("t1", |t| {
        store.delete::<Task>("t1");
        t.done = true;
    }));
    assert!(store.get_server::<Task>("t1").is_none());

    // 5. Concurrent `store.clear()` during `f` is NOT resurrected by stale `patch_server` commit.
    store.upsert(task("t1", "before_clear", false));
    assert!(!store.patch_server::<Task>("t1", |t| {
        store.clear();
        t.done = true;
    }));
    assert!(store.get_server::<Task>("t1").is_none());
}

#[test]
fn patch_server_syncs_dual_payload_fields_and_get_server_is_zero_alloc() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(task("t1", "v0", false), 10);

    // Stack a field-level optimistic overlay over a dual-payload `EntityRecord`.
    let h_field = store.apply_optimistic(|tx| {
        tx.patch_fields(
            "tasks",
            "t1",
            patch(&[("title", FieldOp::Set(EntityValue::Text("opt_field".into())))]),
        );
    });

    // Two consecutive `patch_server` calls keep BOTH typed and relational `EntityRow` in sync
    // while preserving the authoritative server version (`10`) unchanged.
    assert!(store.patch_server::<Task>("t1", |t| {
        t.done = true;
    }));
    assert!(store.patch_server::<Task>("t1", |t| {
        t.project_id = "p2".into();
    }));

    let srv = store.get_server::<Task>("t1").unwrap();
    assert_eq!(srv.title, "v0");
    assert_eq!(srv.project_id, "p2");
    assert!(srv.done);

    let eff = store.get_record::<Task>("t1").unwrap();
    assert_eq!(eff.title, "opt_field");
    assert_eq!(eff.project_id, "p2");
    assert!(eff.done);

    // Stale realtime patch at sequence 10 is still rejected; sequence 11 is NOT dropped and
    // preserves both `done` and `project_id`.
    assert!(!store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("stale".into())))]),
        sequence: 10,
    }));
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("sse_v11".into())))]),
        sequence: 11,
    }));
    store.rollback_optimistic(&h_field);
    let final_rec = store.get_record::<Task>("t1").unwrap();
    assert_eq!(final_rec.title, "sse_v11");
    assert_eq!(final_rec.project_id, "p2");
    assert!(final_rec.done);

    // `CountingAlloc` 0-alloc guard on `store.get_server::<Task>` (with active overlay & tmp: ID).
    store.upsert(task("t_alloc", "ServerBase", false));
    let _ov = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t_alloc", |t| {
            t.title = "LocalEdit".into();
        });
    });
    let tmp = EntityId::temp("alloc_tmp");
    let srv_id = EntityId::new("srv_alloc");
    store.upsert(task(tmp.as_str(), "PromotedBase", false));
    store.promote_temp_id("tasks", &tmp, &srv_id);

    let (_, pos_allocs) = count_allocs(|| {
        let _probe = String::from("positive-control");
    });
    assert!(pos_allocs > 0);

    let (_, warm_allocs) = count_allocs(|| {
        let s = store.get_server::<Task>("t_alloc").unwrap();
        assert_eq!(s.title, "ServerBase");
        let p = store.get_server::<Task>("tmp:alloc_tmp").unwrap();
        assert_eq!(p.id, "srv_alloc");
        assert!(store.get_server::<Task>("missing").is_none());
    });
    assert_eq!(
        warm_allocs, 0,
        "EntityStore::get_server must allocate 0 bytes on warm reads"
    );
}
