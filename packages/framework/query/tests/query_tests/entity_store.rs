//! Comprehensive unit, adversarial, and `CountingAlloc` zero-allocation tests for unified
//! `Entity`, `EntityRecord`, `EntityCache`, `EntityOptimisticTx`, and thread-safe `EntityStore`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_query::{
    Entity, EntityCache, EntityDirtyBatch, EntityId, EntityRecord, EntityRow, EntityStore,
    EntityValue, FieldMap, ManualClock, MutationKind, RecordKey, Shared, SnapshotStamp,
    TempIdPromotion,
};
use nativeview_test_support::count_allocs;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Project {
    id: String,
    name: String,
}

impl Entity for Project {
    const TABLE: &'static str = "projects";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }

    fn rewrite_temp_id(&mut self, tmp: &EntityId, server: &EntityId) -> bool {
        if self.id == tmp.as_str() {
            self.id = server.as_str().to_owned();
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Task {
    id: String,
    project_id: String,
    title: String,
    done: bool,
}

impl Entity for Task {
    const TABLE: &'static str = "tasks";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }

    fn rewrite_temp_id(&mut self, tmp: &EntityId, server: &EntityId) -> bool {
        let mut changed = false;
        if self.id == tmp.as_str() {
            self.id = server.as_str().to_owned();
            changed = true;
        }
        if self.project_id == tmp.as_str() {
            self.project_id = server.as_str().to_owned();
            changed = true;
        }
        changed
    }
}

impl EntityRecord for Task {
    fn to_fields(&self) -> FieldMap {
        let mut m = BTreeMap::new();
        m.insert(
            "project_id".to_owned(),
            EntityValue::Ref(EntityId::new(self.project_id.clone())),
        );
        m.insert("title".to_owned(), EntityValue::Text(self.title.clone()));
        m.insert("done".to_owned(), EntityValue::Bool(self.done));
        m
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        let project_id = fields
            .get("project_id")
            .and_then(|v| v.as_ref_id().map(|e| e.as_str()).or_else(|| v.as_str()))?
            .to_owned();
        let title = fields.get("title")?.as_str()?.to_owned();
        let done = fields.get("done").and_then(EntityValue::as_bool).unwrap_or(false);
        Some(Self {
            id: id.as_str().to_owned(),
            project_id,
            title,
            done,
        })
    }
}

#[test]
fn entity_store_typed_and_relational_warm_reads_and_drain_dirty_are_zero_alloc() {
    let clock = Shared::new(ManualClock::new(1_000));
    let store = EntityStore::with_clock(clock);

    // 1. Seed typed `Project` entities + relational `Task` snapshot rows.
    store.upsert_batch([
        Project {
            id: "p1".into(),
            name: "Alpha".into(),
        },
        Project {
            id: "p2".into(),
            name: "Beta".into(),
        },
    ]);

    let t1 = Task {
        id: "t1".into(),
        project_id: "p1".into(),
        title: "Ship API".into(),
        done: false,
    };
    let t2 = Task {
        id: "t2".into(),
        project_id: "p2".into(),
        title: "Write Tests".into(),
        done: true,
    };
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![
            EntityRow::new("t1", t1.to_fields(), 10),
            EntityRow::new("t2", t2.to_fields(), 10),
        ],
        SnapshotStamp::new(10, 1_000),
        true,
    ));

    // Warm caches (cold reads materialize `EntityRecord` + table list caches once).
    assert_eq!(store.get::<Project>("p1").unwrap().name, "Alpha");
    assert_eq!(store.list::<Project>().len(), 2);
    assert_eq!(store.get_record::<Task>("t1").unwrap().title, "Ship API");
    assert_eq!(store.list_records::<Task>().len(), 2);

    // Warm dirty batch capacity.
    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);
    assert_eq!(dirty.dirty_tables.len(), 2);
    assert_eq!(dirty.dirty_records.len(), 4);

    // Positive control verifying `count_allocs` captures real heap allocations!
    let (_, pos_allocs) = count_allocs(|| {
        let _probe = String::from("positive-control");
    });
    assert!(pos_allocs > 0, "positive control must allocate");

    // Steady-state warm reads on `EntityStore` MUST allocate ZERO bytes!
    let (_, warm_allocs) = count_allocs(|| {
        let p = store.get::<Project>("p1").unwrap();
        assert_eq!(p.name, "Alpha");
        let ps = store.get_server::<Project>("p1").unwrap();
        assert_eq!(ps.name, "Alpha");
        let plist = store.list::<Project>();
        assert_eq!(plist.len(), 2);
        let t = store.get_record::<Task>("t1").unwrap();
        assert_eq!(t.title, "Ship API");
        let tlist = store.list_records::<Task>();
        assert_eq!(tlist.len(), 2);
        let _ = store.record_version("projects", "p1");
        let _ = store.table_version("projects");
        let _ = store.record_status::<Project>("p1");
        let _ = store.record_status_raw("tasks", "t1");
        let _ = store.outbox_summary();
        store.drain_dirty(&mut dirty);
        assert!(dirty.is_empty());
    });
    assert_eq!(
        warm_allocs, 0,
        "EntityStore warm typed/record/list/status/drain_dirty reads must allocate 0 bytes"
    );

    // Direct `EntityCache` zero-alloc `Borrow<str>` warm lookups!
    let mut cache = EntityCache::new();
    cache.upsert_typed(Project {
        id: "p1".into(),
        name: "Alpha".into(),
    });
    let _ = cache.table_typed::<Project>();
    let mut cache_dirty = EntityDirtyBatch::new();
    cache.drain_dirty(&mut cache_dirty);

    let (_, cache_allocs) = count_allocs(|| {
        let p = cache.get_typed::<Project>("p1").unwrap();
        assert_eq!(p.name, "Alpha");
        let ps = cache.get_server_typed::<Project>("p1").unwrap();
        assert_eq!(ps.name, "Alpha");
        let l = cache.table_typed::<Project>();
        assert_eq!(l.len(), 1);
        let _ = cache.record_version("projects", "p1");
        let _ = cache.table_version("projects");
        let _ = cache.record_overlay_status("projects", "p1");
        cache.drain_dirty(&mut cache_dirty);
    });
    assert_eq!(
        cache_allocs, 0,
        "EntityCache Borrow<str> warm lookups and drain_dirty must allocate 0 bytes"
    );

    // Steady-state `drain_dirty` with actual dirty entries moved out of internal queues allocates 0!
    cache.upsert_typed(Project {
        id: "p1".into(),
        name: "Alpha2".into(),
    });
    let (_, drain_nonempty_allocs) = count_allocs(|| {
        cache.drain_dirty(&mut cache_dirty);
    });
    assert_eq!(
        drain_nonempty_allocs, 0,
        "reused EntityDirtyBatch drain_dirty must move existing dirty entries with 0 allocs"
    );
    assert_eq!(cache_dirty.dirty_records.len(), 1);
    assert_eq!(cache_dirty.dirty_tables.len(), 1);
}

#[test]
fn entity_store_overlapping_optimistic_patches_reentrancy_rebasing_and_subscriptions() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert(Task {
        id: "t1".into(),
        project_id: "p1".into(),
        title: "V1".into(),
        done: false,
    });
    store.upsert(Task {
        id: "t2".into(),
        project_id: "p1".into(),
        title: "Second".into(),
        done: false,
    });

    // Subscribe to both table and record; re-entrantly read store inside callbacks (no deadlock!).
    let table_hits = Arc::new(AtomicUsize::new(0));
    let record_hits = Arc::new(AtomicUsize::new(0));
    let th = Arc::clone(&table_hits);
    let rh = Arc::clone(&record_hits);
    let st_t = store.clone();
    let st_r = store.clone();
    let t_sub = store.subscribe_table(
        "tasks",
        Some(Shared::new(move |_tbl| {
            let _ = st_t.list::<Task>();
            th.fetch_add(1, Ordering::Relaxed);
        })),
    );
    let r_sub = store.subscribe_record(
        RecordKey::new("tasks", "t1"),
        Some(Shared::new(move |_| {
            let _ = st_r.get::<Task>("t1");
            rh.fetch_add(1, Ordering::Relaxed);
        })),
    );

    // Batch upsert notifies table subscriber ONCE for the entire batch!
    store.upsert_batch([
        Task {
            id: "t1".into(),
            project_id: "p1".into(),
            title: "V1".into(),
            done: false,
        },
        Task {
            id: "t2".into(),
            project_id: "p1".into(),
            title: "Second+".into(),
            done: false,
        },
    ]);
    assert_eq!(table_hits.load(Ordering::Relaxed), 1);
    assert_eq!(record_hits.load(Ordering::Relaxed), 1);

    // Overlapping optimistic patches on t1 (plus multi-record patch on t2):
    // M1 re-entrantly reads `store` inside `tx.patch` (must NOT deadlock because folded outside lock!).
    let store_for_patch = store.clone();
    let m1 = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t1", move |t| {
            let peer = store_for_patch.get::<Task>("t2").unwrap();
            t.title = format!("Opt1 ({})", peer.title);
        })
        .patch::<Task>("t2", |t| {
            t.done = true;
        });
    });
    let m2 = store.apply_optimistic(|tx| {
        tx.patch::<Task>("t1", |t| {
            t.done = true;
        });
    });
    assert_eq!(m1.touched_count(), 2);
    let t1_both = store.get::<Task>("t1").unwrap();
    assert_eq!(t1_both.title, "Opt1 (Second+)");
    assert!(t1_both.done);
    assert!(store.get::<Task>("t2").unwrap().done);
    assert!(store.record_status::<Task>("t1").is_optimistic);

    // Concurrent server upsert rebases BOTH active overlays onto fresh server truth!
    store.upsert(Task {
        id: "t1".into(),
        project_id: "p_server".into(),
        title: "ServerV2".into(),
        done: false,
    });
    let t1_rebased = store.get::<Task>("t1").unwrap();
    assert_eq!(t1_rebased.project_id, "p_server", "fresh server field preserved");
    assert_eq!(t1_rebased.title, "Opt1 (Second+)", "M1 overlay rebased");
    assert!(t1_rebased.done, "M2 overlay rebased");

    // Partial rollback of M1 preserves M2 AND fresh server fields, and reverts t2!
    store.rollback_optimistic(&m1);
    let t1_after_m1_rb = store.get::<Task>("t1").unwrap();
    assert_eq!(t1_after_m1_rb.project_id, "p_server");
    assert_eq!(t1_after_m1_rb.title, "ServerV2");
    assert!(t1_after_m1_rb.done, "sibling M2 overlay stays intact");
    assert!(!store.get::<Task>("t2").unwrap().done, "multi-record M1 rolled back on t2");
    assert!(!store.record_status::<Task>("t2").is_optimistic);

    // Settling M2 reveals pure server truth.
    store.settle_optimistic(&m2);
    let t1_final = store.get::<Task>("t1").unwrap();
    assert_eq!(t1_final.title, "ServerV2");
    assert!(!t1_final.done);
    assert!(!store.record_status::<Task>("t1").is_optimistic);

    assert!(store.unsubscribe_table(t_sub));
    assert!(store.unsubscribe_record(r_sub));
}

#[test]
fn entity_store_atomic_temp_id_promotion_rewrites_typed_and_relational_fks_under_live_snapshots() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let tmp_proj = EntityId::temp("p1");
    let srv_proj = EntityId::new("proj_42");

    // Seed typed project with `tmp:p1` AND typed task referencing `tmp:p1`.
    store.upsert(Project {
        id: tmp_proj.as_str().to_owned(),
        name: "New Project".into(),
    });
    store.upsert(Task {
        id: "t1".into(),
        project_id: tmp_proj.as_str().to_owned(),
        title: "Child Task".into(),
        done: false,
    });

    // Also enqueue an outbox mutation on a relational child row referencing `tmp:p1`.
    let mut rel_fields = BTreeMap::new();
    rel_fields.insert("project_id".to_owned(), EntityValue::Ref(tmp_proj.clone()));
    rel_fields.insert("title".to_owned(), EntityValue::Text("Outbox Child".into()));
    let _m = store
        .enqueue_outbox("tasks", "t_outbox", MutationKind::Insert { fields: rel_fields })
        .unwrap();

    // Hold live `Shared<E>` UI snapshots across promotion (strong_count >= 2!) to verify CoW!
    let live_proj_snap = store.get::<Project>(tmp_proj.as_str()).unwrap();
    let live_task_snap = store.get::<Task>("t1").unwrap();
    let _live_list_snap = store.list::<Task>();

    // Subscribe to `tmp:p1` before promotion.
    let sub_hits = Arc::new(AtomicUsize::new(0));
    let sh = Arc::clone(&sub_hits);
    let sub_id = store.subscribe_record(
        RecordKey::new("projects", tmp_proj.clone()),
        Some(Shared::new(move |_| {
            sh.fetch_add(1, Ordering::Relaxed);
        })),
    );

    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);

    store.promote_temp_id("projects", &tmp_proj, &srv_proj);

    // 1. Live snapshots held before promotion remain immutable (no aliasing corruption).
    assert_eq!(live_proj_snap.id, "tmp:p1");
    assert_eq!(live_task_snap.project_id, "tmp:p1");

    // 2. Store now serves `proj_42`, rewritten typed child FK, AND resolves `tmp:p1` seamlessly!
    assert_eq!(store.get::<Project>("proj_42").unwrap().id, "proj_42");
    assert_eq!(store.get::<Project>("tmp:p1").unwrap().id, "proj_42");
    assert_eq!(store.get::<Task>("t1").unwrap().project_id, "proj_42");
    assert_eq!(
        store.effective_row("tasks", &EntityId::new("t_outbox")).unwrap().fields["project_id"],
        EntityValue::Ref(srv_proj.clone())
    );
    assert_eq!(store.resolve_id(&tmp_proj), srv_proj);

    // 3. `drain_dirty` emits exact `TempIdPromotion` event!
    store.drain_dirty(&mut dirty);
    assert_eq!(
        dirty.temp_promotions,
        vec![TempIdPromotion {
            table: "projects".into(),
            tmp_id: tmp_proj.clone(),
            server_id: srv_proj.clone(),
        }]
    );

    // 4. Stable `EntitySubId` received promotion notification and unsubscribes cleanly!
    assert_eq!(sub_hits.load(Ordering::Relaxed), 1);
    assert!(store.unsubscribe_record(sub_id));

    // 5. Looking up via `tmp:p1` after promotion is STILL zero-alloc thanks to `Borrow<str>`!
    let (_, tmp_lookup_allocs) = count_allocs(|| {
        let p = store.get::<Project>("tmp:p1").unwrap();
        assert_eq!(p.id, "proj_42");
        let ps = store.get_server::<Project>("tmp:p1").unwrap();
        assert_eq!(ps.id, "proj_42");
        let st = store.record_status::<Project>("tmp:p1");
        assert!(!st.is_temp, "resolved ID is no longer a temp ID");
    });
    assert_eq!(tmp_lookup_allocs, 0);
}

#[test]
fn entity_store_commit_typed_promotion_atomic_single_batch_with_sibling_overlay() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let tmp_id = EntityId::temp("p9");
    let srv_id = EntityId::new("proj_99");

    let insert_handle = store.apply_optimistic(|tx| {
        tx.insert(Project {
            id: tmp_id.as_str().to_owned(),
            name: "Draft".into(),
        });
    });
    let sibling_handle = store.apply_optimistic(|tx| {
        tx.patch::<Project>(tmp_id.clone(), |p| {
            p.name = format!("{} + sibling", p.name);
        });
    });

    let hits = Arc::new(AtomicUsize::new(0));
    let h_cb = Arc::clone(&hits);
    let sub = store.subscribe_record(
        RecordKey::new("projects", tmp_id.clone()),
        Some(Shared::new(move |_| {
            h_cb.fetch_add(1, Ordering::Relaxed);
        })),
    );

    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);

    store.commit_typed_promotion(
        &insert_handle,
        &tmp_id,
        Project {
            id: srv_id.as_str().to_owned(),
            name: "ServerConfirmed".into(),
        },
    );

    assert_eq!(
        hits.load(Ordering::Relaxed),
        1,
        "commit_typed_promotion must emit exactly ONE notification batch"
    );
    assert_eq!(store.resolve_id(&tmp_id), srv_id);
    assert_eq!(
        store.get::<Project>("proj_99").unwrap().name,
        "ServerConfirmed + sibling",
        "surviving sibling overlay must rebase cleanly onto confirmed server truth"
    );
    store.drain_dirty(&mut dirty);
    assert_eq!(
        dirty.temp_promotions,
        vec![TempIdPromotion {
            table: "projects".into(),
            tmp_id,
            server_id: srv_id,
        }]
    );

    store.settle_optimistic(&sibling_handle);
    assert_eq!(store.get::<Project>("proj_99").unwrap().name, "ServerConfirmed");
    assert!(store.unsubscribe_record(sub));
}

#[test]
fn entity_store_and_cache_patch_server_notifies_wakes_and_resolves_temp_ids() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct OtherTask {
        id: String,
    }
    impl Entity for OtherTask {
        const TABLE: &'static str = "tasks";
        fn entity_id(&self) -> EntityId {
            EntityId::new(self.id.clone())
        }
    }

    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    let tmp_id = EntityId::temp("t7");
    let srv_id = EntityId::new("task_7");
    store.upsert(Task {
        id: tmp_id.as_str().to_owned(),
        project_id: "p1".into(),
        title: "v0".into(),
        done: false,
    });
    store.promote_temp_id("tasks", &tmp_id, &srv_id);

    let m1 = store.apply_optimistic(|tx| {
        tx.patch::<Task>("task_7", |t| {
            t.title = "local_edit".into();
        });
    });

    let rec_snapshots = Arc::new(std::sync::Mutex::new(Vec::new()));
    let tbl_hits = Arc::new(AtomicUsize::new(0));
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let rs = Arc::clone(&rec_snapshots);
    let th = Arc::clone(&tbl_hits);
    let wh = Arc::clone(&wake_hits);
    let st_rec = store.clone();
    let st_wake = store.clone();
    let r_sub = store.subscribe_record(
        RecordKey::new("tasks", srv_id.clone()),
        Some(Shared::new(move |_| {
            // Re-entrant read inside subscriber sees rebased effective value AND updated server.
            let eff = st_rec.get::<Task>("task_7").unwrap();
            let srv = st_rec.get_server::<Task>("task_7").unwrap();
            rs.lock().unwrap().push((
                eff.title.clone(),
                eff.done,
                srv.title.clone(),
                srv.done,
            ));
        })),
    );
    let t_sub = store.subscribe_table(
        "tasks",
        Some(Shared::new(move |_| {
            th.fetch_add(1, Ordering::Relaxed);
        })),
    );
    let wake_tok = store.set_wake_callback(Shared::new(move || {
        let _ = st_wake.get_server::<Task>("task_7");
        wh.fetch_add(1, Ordering::Relaxed);
    }));

    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);
    assert!(
        dirty
            .dirty_records
            .iter()
            .any(|(t, id, ver)| t == "tasks" && id.as_str() == "task_7" && *ver > 0),
        "promoted server_id must be reported dirty and cleared on drain_dirty"
    );

    // Wrong `Entity` type on the same table returns `None` / `false` without firing callbacks.
    assert!(store.get_server::<OtherTask>("task_7").is_none());
    assert!(!store.patch_server::<OtherTask>("task_7", |_| {}));
    assert!(rec_snapshots.lock().unwrap().is_empty());
    assert_eq!(wake_hits.load(Ordering::Relaxed), 0);

    // Patching via promoted `tmp:` ID resolves cleanly, notifies once, and dirties record + table.
    assert!(store.patch_server::<Task>("tmp:t7", |t| {
        t.done = true;
    }));
    assert_eq!(
        *rec_snapshots.lock().unwrap(),
        vec![("local_edit".to_owned(), true, "v0".to_owned(), true)]
    );
    assert_eq!(tbl_hits.load(Ordering::Relaxed), 1);
    assert_eq!(wake_hits.load(Ordering::Relaxed), 1);
    store.drain_dirty(&mut dirty);
    assert_eq!(dirty.dirty_records.len(), 1);
    assert_eq!(dirty.dirty_tables.len(), 1);

    store.rollback_optimistic(&m1);
    assert_eq!(
        *rec_snapshots.lock().unwrap(),
        vec![
            ("local_edit".to_owned(), true, "v0".to_owned(), true),
            ("v0".to_owned(), true, "v0".to_owned(), true),
        ]
    );
    assert_eq!(store.get::<Task>("tmp:t7").unwrap().title, "v0");
    assert!(store.get::<Task>("tmp:t7").unwrap().done);
    store.clear_wake_callback(wake_tok);
    assert!(store.unsubscribe_record(r_sub));
    assert!(store.unsubscribe_table(t_sub));

    // Direct `EntityCache::get_server_typed` & `patch_server_typed` behavior.
    let mut cache = EntityCache::new();
    cache.upsert_typed(Task {
        id: "c1".into(),
        project_id: "p1".into(),
        title: "base".into(),
        done: false,
    });
    assert!(cache.patch_server_typed::<Task>("c1", |t| {
        t.done = true;
    }));
    let c_srv = cache.get_server_typed::<Task>("c1").unwrap();
    assert_eq!(c_srv.title, "base");
    assert!(c_srv.done);
    assert!(!cache.patch_server_typed::<Task>("missing", |_| {}));
}
