//! Permanent adversarial regressions for server-baseline reads and partial server patches:
//! authoritative version preservation, monotonic `server_rev` CAS (including delete+upsert ABA),
//! `get_server_record` / `patch_server_record` over relational rows (snapshots, realtime patches,
//! outbox commits) with `CountingAlloc` zero-alloc guards, primary-key immutability rejection, and
//! lock-free entity drops that re-enter `CacheLock`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_query::{
    CommitOutcome, Entity, EntityCache, EntityId, EntityRecord, EntityRow, EntityStore,
    EntityValue, FieldMap, FieldOp, ManualClock, MutationKind, RealtimeRowPatch, RecordKey, Shared,
    SnapshotStamp,
};
use nativeview_test_support::count_allocs;

use crate::{patch, task, Task};

#[test]
fn patch_server_preserves_unversioned_zero_version_for_snapshots_realtime_and_delete() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(task("t_keep", "local_keep", false));
    store.upsert(task("t_removed", "local_removed", false));
    store.upsert(task("t_rt", "local_rt", false));
    store.upsert(task("t_del", "local_del", false));

    // Repeated `patch_server` calls on unversioned (`version == 0`) rows MUST NOT fabricate a
    // synthetic server version.
    for step in 0..3 {
        assert!(store.patch_server::<Task>("t_keep", |t| {
            t.title = format!("patched_keep_{step}");
        }));
        assert!(store.patch_server::<Task>("t_removed", |t| {
            t.title = format!("patched_removed_{step}");
        }));
        assert!(store.patch_server::<Task>("t_rt", |t| {
            t.title = format!("patched_rt_{step}");
        }));
        assert!(store.patch_server::<Task>("t_del", |t| {
            t.title = format!("patched_del_{step}");
        }));
    }

    // 1. `apply_table_snapshot(sequence = 1, replace_table = true)` MUST update `"t_keep"` AND
    // tombstone `"t_removed"` cleanly (neither blocked by fabricated `version > 1`).
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![
            EntityRow::new("t_keep", task("t_keep", "snap_v1", true).to_fields(), 1),
            EntityRow::new("t_rt", task("t_rt", "snap_rt_v0", false).to_fields(), 0),
        ],
        SnapshotStamp::new(1, 2_000),
        true,
    ));
    let kept = store.get_server_record::<Task>("t_keep").unwrap();
    assert_eq!(kept.title, "snap_v1");
    assert!(kept.done);
    assert!(
        store.get_server_record::<Task>("t_removed").is_none(),
        "replace_table snapshot at sequence 1 must tombstone unversioned rows after patch_server"
    );

    // 2. Unversioned row patched multiple times still accepts `apply_realtime_patch(sequence = 1)`.
    let store_rt = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store_rt.upsert(task("t_rt", "v0", false));
    assert!(store_rt.patch_server::<Task>("t_rt", |t| t.done = true));
    assert!(store_rt.patch_server::<Task>("t_rt", |t| t.project_id = "p2".into()));
    assert!(store_rt.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t_rt"),
        fields: task("t_rt", "rt_seq_1", false).to_fields(),
        sequence: 1,
    }));
    assert_eq!(
        store_rt.get_server_record::<Task>("t_rt").unwrap().title,
        "rt_seq_1"
    );

    // 3. Deleting an unversioned row after repeated `patch_server` MUST NOT poison
    // `deletion_watermarks` with a fabricated non-zero version.
    let mut cache = EntityCache::new();
    cache.upsert_typed(task("t_del", "v0", false));
    assert!(cache.patch_server_typed::<Task>("t_del", |t| t.done = true));
    assert!(cache.patch_server_typed::<Task>("t_del", |t| t.title = "v0_b".into()));
    cache.delete_record("tasks", "t_del");
    assert_eq!(
        cache.deletion_watermark(&RecordKey::new("tasks", "t_del")),
        None,
        "deleting an unversioned patched row must not record a fabricated deletion watermark"
    );
    assert!(cache.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: EntityId::new("t_del"),
        fields: task("t_del", "reborn_seq_1", true).to_fields(),
        sequence: 1,
    }));
    assert_eq!(
        cache.get_server_record::<Task>("t_del").unwrap().title,
        "reborn_seq_1"
    );
}

#[test]
fn patch_server_preserves_versioned_dual_payload_for_realtime_and_stampless_outbox_commit() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(task("t1", "v10", false), 10);
    store.upsert_record(task("t2", "v10", false), 10);

    // Enqueue a queued outbox patch on `"t2"` capturing `base_version == 10`.
    let mid = store
        .enqueue_outbox(
            "tasks",
            "t2",
            MutationKind::Patch {
                patch: patch(&[("title", FieldOp::Set(EntityValue::Text("outbox_title".into())))]),
            },
        )
        .unwrap();

    // Repeated `patch_server` calls on both `"t1"` and `"t2"` MUST keep `version == 10`.
    for i in 0..3 {
        assert!(store.patch_server::<Task>("t1", |t| {
            t.done = true;
            t.project_id = format!("p_{i}");
        }));
        assert!(store.patch_server::<Task>("t2", |t| {
            t.done = true;
            t.project_id = format!("p_{i}");
        }));
    }

    // 1. `"t1"` rejects stale sequence 10 and accepts sequence 11.
    assert!(!store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("stale_10".into())))]),
        sequence: 10,
    }));
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("rt_11".into())))]),
        sequence: 11,
    }));
    let t1 = store.get_server_record::<Task>("t1").unwrap();
    assert_eq!(t1.title, "rt_11");
    assert_eq!(t1.project_id, "p_2");
    assert!(t1.done);

    // 2. Stampless outbox commit on `"t2"` computes `base_version + 1 == 11`, which MUST be
    // accepted (`11 >= 10`) instead of dropped, preserving both outbox & `patch_server` fields.
    let committed = store.with_cache_and_outbox(|cache, outbox| {
        let token = outbox.begin_dispatch(mid, 1_000).unwrap();
        outbox.commit_mutation(
            cache,
            token,
            CommitOutcome {
                server_id: None,
                server_row: None,
                stamp: None,
            },
        )
    });
    assert!(committed);
    let t2 = store.get_server_record::<Task>("t2").unwrap();
    assert_eq!(t2.title, "outbox_title");
    assert_eq!(t2.project_id, "p_2");
    assert!(t2.done);
}

#[test]
fn server_record_ops_work_after_snapshot_realtime_and_outbox_with_zero_alloc_warm_reads() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![
            EntityRow::new("t1", task("t1", "Snap1", false).to_fields(), 5),
            EntityRow::new("t2", task("t2", "Snap2", false).to_fields(), 5),
        ],
        SnapshotStamp::new(5, 1_000),
        true,
    ));

    // Undecoded snapshot rows return `None` on typed-only `get_server`, and decode cleanly via
    // `get_server_record` while ignoring active optimistic overlays.
    let ov_t1 = store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("t1", |t| {
            t.title = "OptTitle".into();
        });
    });
    assert!(store.get_server::<Task>("t1").is_none());
    let s1 = store.get_server_record::<Task>("t1").unwrap();
    assert_eq!(s1.title, "Snap1");
    assert!(!s1.done);
    assert_eq!(store.get_record::<Task>("t1").unwrap().title, "OptTitle");

    // Direct cold `patch_server_record` on undecoded `"t2"` works without prior decode, rebases
    // sibling overlays, preserves `version == 5`, and syncs relational fields.
    let ov_t2 = store.apply_optimistic(|tx| {
        tx.patch_fields(
            "tasks",
            "t2",
            patch(&[("title", FieldOp::Set(EntityValue::Text("OptFieldT2".into())))]),
        );
    });
    assert!(store.patch_server_record::<Task>("t2", |t| {
        t.done = true;
        t.project_id = "p_snap".into();
    }));
    let srv_t2 = store.get_server_record::<Task>("t2").unwrap();
    assert_eq!(srv_t2.title, "Snap2");
    assert_eq!(srv_t2.project_id, "p_snap");
    assert!(srv_t2.done);
    let eff_t2 = store.get_record::<Task>("t2").unwrap();
    assert_eq!(eff_t2.title, "OptFieldT2");
    assert_eq!(eff_t2.project_id, "p_snap");
    assert!(eff_t2.done);
    store.rollback_optimistic(&ov_t2);
    assert_eq!(store.get_record::<Task>("t2").unwrap().title, "Snap2");

    // After `RealtimeRowPatch::Patch` (which resets `typed` to `None`), `get_server_record` and
    // `patch_server_record` work seamlessly and preserve `sequence == 6`.
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: EntityId::new("t1"),
        patch: patch(&[("project_id", FieldOp::Set(EntityValue::Ref("p_rt".into())))]),
        sequence: 6,
    }));
    assert!(store.get_server::<Task>("t1").is_none());
    assert!(store.patch_server_record::<Task>("t1", |t| {
        t.done = true;
    }));
    let s1_after = store.get_server_record::<Task>("t1").unwrap();
    assert_eq!(s1_after.title, "Snap1");
    assert_eq!(s1_after.project_id, "p_rt");
    assert!(s1_after.done);
    let eff_t1 = store.get_record::<Task>("t1").unwrap();
    assert_eq!(eff_t1.title, "OptTitle");
    assert_eq!(eff_t1.project_id, "p_rt");
    assert!(eff_t1.done);
    store.rollback_optimistic(&ov_t1);

    // After outbox commit (`commit_server_row_inner`, `typed: None`), `get_server_record` and
    // `patch_server_record` read and patch cleanly.
    let tmp = EntityId::temp("rec_1");
    let srv = EntityId::new("srv_rec_1");
    let mid = store
        .enqueue_outbox(
            "tasks",
            tmp.clone(),
            MutationKind::Insert {
                fields: task(tmp.as_str(), "OutboxCreated", false).to_fields(),
            },
        )
        .unwrap();
    assert!(store.with_cache_and_outbox(|cache, outbox| {
        let tok = outbox.begin_dispatch(mid, 1_000).unwrap();
        outbox.commit_mutation(
            cache,
            tok,
            CommitOutcome {
                server_id: Some(srv.clone()),
                server_row: None,
                stamp: Some(SnapshotStamp::new(20, 2_000)),
            },
        )
    }));
    let outbox_srv = store.get_server_record::<Task>("tmp:rec_1").unwrap();
    assert_eq!(outbox_srv.id, "srv_rec_1");
    assert_eq!(outbox_srv.title, "OutboxCreated");
    assert!(store.patch_server_record::<Task>("tmp:rec_1", |t| {
        t.done = true;
    }));
    assert!(store.get_server_record::<Task>("srv_rec_1").unwrap().done);

    // `CountingAlloc` zero-alloc guard on warm `EntityStore::get_server_record` (including
    // promoted `tmp:` IDs and active overlays) and `EntityCache::get_server_record`.
    let _ov_warm = store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("t1", |t| t.title = "WarmOverlay".into());
    });
    let (_, pos) = count_allocs(|| {
        let _probe = String::from("positive-control");
    });
    assert!(pos > 0);
    let (_, warm_store_allocs) = count_allocs(|| {
        let a = store.get_server_record::<Task>("t1").unwrap();
        assert_eq!(a.title, "Snap1");
        let b = store.get_server_record::<Task>("tmp:rec_1").unwrap();
        assert_eq!(b.id, "srv_rec_1");
        assert!(store.get_server_record::<Task>("missing").is_none());
    });
    assert_eq!(
        warm_store_allocs, 0,
        "warm EntityStore::get_server_record must allocate 0 bytes"
    );

    let mut cache = EntityCache::new();
    assert!(cache.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new("c1", task("c1", "CacheSnap", false).to_fields(), 1)],
        SnapshotStamp::new(1, 1_000),
        true,
    ));
    assert_eq!(cache.get_server_record::<Task>("c1").unwrap().title, "CacheSnap");
    let (_, warm_cache_allocs) = count_allocs(|| {
        let c = cache.get_server_record::<Task>("c1").unwrap();
        assert_eq!(c.title, "CacheSnap");
    });
    assert_eq!(
        warm_cache_allocs, 0,
        "warm EntityCache::get_server_record must allocate 0 bytes"
    );
    assert!(cache.patch_server_record::<Task>("c1", |t| t.done = true));
    assert!(cache.get_server_record::<Task>("c1").unwrap().done);
}

#[test]
fn server_rev_cas_guards_aba_and_concurrent_writes_and_rejects_pk_mutation() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(task("t1", "v0", false));

    // 1. Concurrent `delete` + `upsert` (ABA with identical `version == 0`) during `patch_server`
    // MUST be rejected by `server_rev` CAS.
    assert!(!store.patch_server::<Task>("t1", |t| {
        store.delete::<Task>("t1");
        store.upsert(task("t1", "recreated_v0", false));
        t.done = true;
    }));
    let after_aba = store.get_server::<Task>("t1").unwrap();
    assert_eq!(after_aba.title, "recreated_v0");
    assert!(!after_aba.done);

    // 2. Concurrent `patch_server` inside `patch_server` (same `version == 0`) MUST reject outer.
    assert!(!store.patch_server::<Task>("t1", |t| {
        assert!(store.patch_server::<Task>("t1", |inner| {
            inner.project_id = "inner_won".into();
        }));
        t.project_id = "outer_stale".into();
    }));
    assert_eq!(store.get_server::<Task>("t1").unwrap().project_id, "inner_won");

    // 3. Concurrent `get_server_record` read memoization during `patch_server_record` does NOT
    // spuriously fail CAS, whereas concurrent `apply_realtime_patch` DOES reject stale patch.
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new("r1", task("r1", "Snap", false).to_fields(), 1)],
        SnapshotStamp::new(1, 1_000),
        false,
    ));
    assert!(store.patch_server_record::<Task>("r1", |t| {
        assert_eq!(store.get_server_record::<Task>("r1").unwrap().title, "Snap");
        t.done = true;
    }));
    assert!(store.get_server_record::<Task>("r1").unwrap().done);

    assert!(!store.patch_server_record::<Task>("r1", |t| {
        assert!(store.apply_realtime_patch(RealtimeRowPatch::Patch {
            table: "tasks".into(),
            id: EntityId::new("r1"),
            patch: patch(&[("title", FieldOp::Set(EntityValue::Text("RTWon".into())))]),
            sequence: 2,
        }));
        t.title = "StalePatch".into();
    }));
    assert_eq!(store.get_server_record::<Task>("r1").unwrap().title, "RTWon");

    // 4. Primary-key immutability: mutating `entity_id()` in `f` returns `false`, leaves record
    // untouched, and fires zero subscriber or wake callbacks.
    let hits = Arc::new(AtomicUsize::new(0));
    let h_cb = Arc::clone(&hits);
    let sub = store.subscribe_table(
        "tasks",
        Some(Shared::new(move |_| {
            h_cb.fetch_add(1, Ordering::Relaxed);
        })),
    );
    let w_cb = Arc::clone(&hits);
    let wake_tok = store.set_wake_callback(Shared::new(move || {
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));

    assert!(!store.patch_server::<Task>("t1", |t| {
        t.id = "t_hijack".into();
        t.done = true;
    }));
    assert!(!store.patch_server_record::<Task>("r1", |t| {
        t.id = "r_hijack".into();
        t.title = "Mutated".into();
    }));
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert_eq!(store.get_server::<Task>("t1").unwrap().id, "t1");
    assert!(!store.get_server::<Task>("t1").unwrap().done);
    assert!(store.get_server::<Task>("t_hijack").is_none());
    assert_eq!(store.get_server_record::<Task>("r1").unwrap().title, "RTWon");
    assert!(store.get_server_record::<Task>("r_hijack").is_none());

    let mut cache = EntityCache::new();
    cache.upsert_record(task("c1", "Base", false), 1);
    assert!(!cache.patch_server_typed::<Task>("c1", |t| t.id = "c2".into()));
    assert!(!cache.patch_server_record::<Task>("c1", |t| t.id = "c2".into()));
    assert_eq!(cache.get_server_typed::<Task>("c1").unwrap().id, "c1");

    store.clear_wake_callback(wake_tok);
    assert!(store.unsubscribe_table(sub));
}

#[test]
fn reentrant_drop_never_executes_inside_cache_lock_during_patch_server_or_overlay_rebase() {
    #[derive(Clone)]
    struct DropProbe {
        id: String,
        val: u32,
        store: EntityStore,
        drop_reads: Arc<AtomicUsize>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            // Re-entering `EntityStore` (`CacheLock`) inside `Drop` deadlocks on native `Mutex`
            // and panics with `BorrowMutError` on single-threaded `RefCell` if dropped under lock.
            let _ = self.store.get_server::<Self>(&self.id);
            let _ = self.store.get::<Self>(&self.id);
            self.drop_reads.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl Entity for DropProbe {
        const TABLE: &'static str = "drop_probes";

        fn entity_id(&self) -> EntityId {
            EntityId::new(self.id.clone())
        }
    }

    impl EntityRecord for DropProbe {
        fn to_fields(&self) -> FieldMap {
            let mut m = BTreeMap::new();
            m.insert("val".to_owned(), EntityValue::Int(i64::from(self.val)));
            m
        }

        fn from_fields(_id: &EntityId, _fields: &FieldMap) -> Option<Self> {
            None
        }
    }

    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let drop_reads = Arc::new(AtomicUsize::new(0));
    let mk = |id: &str, val: u32| DropProbe {
        id: id.into(),
        val,
        store: store.clone(),
        drop_reads: Arc::clone(&drop_reads),
    };

    // 1. Seed & warm `list()` cache (`cached_typed_list` holds `Shared<DropProbe>`), then
    // `patch_server` with no overlay -> replaces `server`, `materialized_typed`, and list cache.
    store.upsert(mk("d1", 1));
    assert_eq!(store.list::<DropProbe>().len(), 1);
    assert!(store.patch_server::<DropProbe>("d1", |d| d.val = 2));
    assert_eq!(store.get_server::<DropProbe>("d1").unwrap().val, 2);

    // 2. Active `tx.patch` overlay + warm `list()` cache, then `patch_server` -> triggers
    // `recompute_jobs_outside_lock` replacing old `cell.materialized_typed` strictly outside lock.
    let h1 = store.apply_optimistic(|tx| {
        tx.patch::<DropProbe>("d1", |d| d.val += 100);
    });
    assert_eq!(store.list::<DropProbe>()[0].val, 102);
    assert!(store.patch_server::<DropProbe>("d1", |d| d.val = 3));
    assert_eq!(store.get::<DropProbe>("d1").unwrap().val, 103);

    // 3. Recompute retry path: overlay closure pushes a concurrent overlay during
    // `recompute_jobs_outside_lock`, causing `optimistic_rev != rev` so computed `result` is
    // discarded and retried — discarded `Shared<DropProbe>` MUST drop strictly outside lock.
    let fired = Arc::new(AtomicUsize::new(0));
    let f_clone = Arc::clone(&fired);
    let st_clone = store.clone();
    let h_retry = store.apply_optimistic(|tx| {
        tx.patch::<DropProbe>("d1", move |d| {
            if f_clone.fetch_add(1, Ordering::Relaxed) == 1 {
                let _ = st_clone.apply_optimistic(|inner_tx| {
                    inner_tx.patch::<DropProbe>("d1", |x| x.val += 1);
                });
            }
            d.val += 10;
        });
    });
    assert!(store.patch_server::<DropProbe>("d1", |d| d.val = 4));
    assert_eq!(store.get::<DropProbe>("d1").unwrap().val, 115);

    // 4. Rejected `patch_server` paths (PK mutation + CAS conflict) drop `next` & `baseline`
    // strictly outside lock.
    assert!(!store.patch_server::<DropProbe>("d1", |d| d.id = "wrong".into()));
    assert!(!store.patch_server::<DropProbe>("d1", |d| {
        store.upsert(mk("d1", 9));
        d.val = 999;
    }));
    assert_eq!(store.get_server::<DropProbe>("d1").unwrap().val, 9);

    // 5. `patch_server_record`, `tx.insert` + `rollback_optimistic`, `delete`, and `clear`.
    store.upsert_record(mk("d2", 20), 1);
    assert!(store.patch_server_record::<DropProbe>("d2", |d| d.val = 21));
    assert_eq!(store.get_server::<DropProbe>("d2").unwrap().val, 21);
    let h_ins = store.apply_optimistic(|tx| {
        tx.insert(mk("d_tmp", 50));
    });
    store.rollback_optimistic(&h_ins);
    store.rollback_optimistic(&h_retry);
    store.rollback_optimistic(&h1);
    store.delete::<DropProbe>("d1");
    store.clear();

    assert!(
        drop_reads.load(Ordering::Relaxed) >= 8,
        "DropProbe::drop must have executed and re-entered CacheLock across all paths"
    );
}

#[test]
fn entity_store_and_cache_len_is_empty_track_effective_records_with_zero_allocs() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 1. Live server records across multiple tables (typed + dual + snapshot).
    store.upsert(task("t1", "A", false));
    store.upsert_record(task("t2", "B", false), 1);
    assert!(store.apply_table_snapshot(
        "projects",
        vec![
            EntityRow::new("p1", BTreeMap::new(), 1),
            EntityRow::tombstone("p_dead", 1),
        ],
        SnapshotStamp::new(1, 1_000),
        true,
    ));
    assert_eq!(store.len(), 3, "server tombstones must not be counted");
    assert!(!store.is_empty());

    // 2. Optimistic patch on missing or tombstoned records must NOT inflate `len`.
    let opt_noop = store.apply_optimistic(|tx| {
        tx.patch::<Task>("missing_task", |t| t.done = true);
        tx.patch_fields(
            "projects",
            "p_dead",
            patch(&[("name", FieldOp::Set(EntityValue::Text("ghost".into())))]),
        );
    });
    assert_eq!(store.len(), 3);
    store.rollback_optimistic(&opt_noop);

    // 3. Optimistic inserts (typed on missing + field over tombstone) increment `len`.
    let opt_ins = store.apply_optimistic(|tx| {
        tx.insert(task("tmp:t3", "OptNew", false));
        tx.insert_fields("projects", "p_dead", BTreeMap::new());
    });
    assert_eq!(store.len(), 5);

    // 4. Optimistic deletes over live server & optimistic records decrement `len`.
    let opt_del = store.apply_optimistic(|tx| {
        tx.delete::<Task>("t1");
        tx.delete_raw("projects", "p1");
        tx.delete::<Task>("tmp:t3");
    });
    assert_eq!(store.len(), 2);

    // 5. Deleting remaining live records yields `len == 0` and `is_empty() == true`.
    let opt_del_rest = store.apply_optimistic(|tx| {
        tx.delete::<Task>("t2");
        tx.delete_raw("projects", "p_dead");
    });
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 6. Rollback restores exact counts; realtime server delete decrements cleanly.
    store.rollback_optimistic(&opt_del_rest);
    assert_eq!(store.len(), 2);
    store.rollback_optimistic(&opt_del);
    assert_eq!(store.len(), 5);
    store.rollback_optimistic(&opt_ins);
    assert_eq!(store.len(), 3);
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Delete {
        table: "tasks".into(),
        id: EntityId::new("t2"),
        sequence: 2,
    }));
    assert_eq!(store.len(), 2);

    // 7. `CountingAlloc` zero-alloc guard for `EntityStore::{len, is_empty}` and
    //    `EntityCache::{record_count, is_empty}` with positive control.
    let (_, pos) = count_allocs(|| {
        let _probe = String::from("len-positive-control");
    });
    assert!(pos > 0);

    let (store_sum, store_allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for _ in 0..100 {
            acc += store.len();
            acc += usize::from(store.is_empty());
        }
        acc
    });
    assert_eq!(store_sum, 200);
    assert_eq!(
        store_allocs, 0,
        "EntityStore::len/is_empty must allocate 0 bytes"
    );

    let mut cache = EntityCache::new();
    cache.upsert_typed(task("c1", "Cache1", false));
    assert!(cache.apply_realtime_patch(RealtimeRowPatch::Delete {
        table: "tasks".into(),
        id: EntityId::new("c_dead"),
        sequence: 1,
    }));
    let (cache_sum, cache_allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for _ in 0..100 {
            acc += cache.record_count();
            acc += usize::from(cache.is_empty());
        }
        acc
    });
    assert_eq!(cache_sum, 100);
    assert_eq!(
        cache_allocs, 0,
        "EntityCache::record_count/is_empty must allocate 0 bytes"
    );
}
