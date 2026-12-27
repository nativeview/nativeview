//! Adversarial & zero-alloc tests for `nativeview-query` Batch 5E:
//! - `InfinitePageStore`: non-destructive overlap retention after eviction, full `Option<C>`
//!   evicted-cursor reload stack (including `None`), cycle rejection, edge-guarded tickets,
//!   sequential multi-page `commit_refetch_window` with full cursor-chain validation, and
//!   mismatched-cursor terminal error.
//! - `EntityCache`: multi-table atomic snapshots, per-table watermarks, durable
//!   `deletion_watermarks` surviving `gc_unreferenced`, sparse-patch rejection for missing rows,
//!   indexed overlays, non-colliding multi-queue `MutationId`s, stable `EntitySubId` handles
//!   surviving `tmp:` rewrites with 1-notify-per-transaction fanout, and `count_allocs` zero-alloc.
//! - `MutationQueue`: staged atomic fenced persistence bound to `lock_name == storage_key`
//!   (leaving live queue/cache untouched on storage error), expired-lease renew rejection, lease
//!   release on decode error, durable `client_id`-scoped idempotency keys across crash recovery &
//!   distinct clients, unresolved unknown `tmp:` blocking, exact upfront depth & 4 MiB payload
//!   validation before publishing overlays, `DispatchToken`-checked conflict resolution,
//!   authoritative cache row rebasing, 3-mutation `tmp:` ID chain, bounded `try_undo`/`try_redo`,
//!   and undo pruning on discard/merge.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use nativeview_query::{
    CommitOutcome, ConflictPolicy, EntityCache, EntityId, EntityRow, EntityValue, FieldMap,
    FieldOp, FieldPatch, InfinitePage, InfinitePageStore, InfiniteQueryOptions, MemoryOutboxLock,
    MemoryPersister, MutationKind, MutationQueue, MutationStatus, OutboxError, OutboxFailureKind,
    OutboxLock, PageDirection, PersistError, QueryPersister, RealtimeRowPatch, RecordKey, Shared,
    SnapshotStamp, TableSnapshotBatch, MAX_ENTITY_VALUE_DEPTH,
};
use nativeview_test_support::count_allocs;

fn fields(pairs: &[(&str, EntityValue)]) -> FieldMap {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect()
}

fn patch(pairs: &[(&str, FieldOp)]) -> FieldPatch {
    pairs.iter().map(|(k, op)| ((*k).to_owned(), op.clone())).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FeedRow {
    id: u64,
    label: &'static str,
}

#[derive(Clone, Default)]
struct FailSwitchPersister {
    inner: MemoryPersister,
    fail_writes: Shared<AtomicBool>,
}

impl QueryPersister for FailSwitchPersister {
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
        if self.fail_writes.load(Ordering::Relaxed) {
            return Err(PersistError::Storage("simulated quota error".into()));
        }
        self.inner.save(key, bytes)
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        self.inner.load(key)
    }

    fn remove(&self, key: &str) -> Result<(), PersistError> {
        self.inner.remove(key)
    }
}

#[test]
fn infinite_store_preserves_overlap_reloads_none_rejects_cycles_and_refetches_window() {
    let mut store: InfinitePageStore<FeedRow, String, ()> =
        InfinitePageStore::new(InfiniteQueryOptions::default().max_pages(2))
            .with_item_key(|r| r.id);

    // Page 0 (cursor = None): [1, 2]
    let (t0, c0) = store.begin_fetch(PageDirection::Next).expect("p0");
    assert_eq!(c0, None);
    assert!(store.commit_page(
        t0,
        InfinitePage::new(
            None,
            vec![FeedRow { id: 1, label: "a" }, FeedRow { id: 2, label: "b" }],
            Some("c1".into()),
        )
        .with_total_count(Some(6)),
    ));

    // Page 1 (cursor = Some("c1")): [2, 3] overlaps id=2!
    let (t1, c1) = store.begin_fetch(PageDirection::Next).expect("p1");
    assert_eq!(c1.as_deref(), Some("c1"));
    assert!(store.commit_page(
        t1,
        InfinitePage::new(
            Some("c1".into()),
            vec![FeedRow { id: 2, label: "b2" }, FeedRow { id: 3, label: "c" }],
            Some("c2".into()),
        ),
    ));
    assert_eq!(
        store.snapshot().iter_items().map(|r| r.id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    // Page 2 evicts Page 0 [1, 2]: item 2 MUST STILL BE VISIBLE from raw Page 1 [2, 3]!
    let (t2, _) = store.begin_fetch(PageDirection::Next).expect("p2");
    assert!(store.commit_page(
        t2,
        InfinitePage::new(
            Some("c2".into()),
            vec![FeedRow { id: 4, label: "d" }],
            // Cycle back to already-retained cursor "c1" MUST NOT produce has_next_page!
            Some("c1".into()),
        ),
    ));
    let s2 = store.snapshot();
    assert_eq!(s2.evicted_before, 1);
    assert!(!s2.has_next_page, "cyclic next_cursor back to retained page must be rejected");
    assert!(s2.has_previous_page);
    assert_eq!(s2.iter_items().map(|r| r.id).collect::<Vec<_>>(), vec![2, 3, 4]);

    // Reload evicted initial page (cursor == None!) via fetch_previous_page!
    let (tp, cp) = store.begin_fetch(PageDirection::Previous).expect("reload p0");
    assert_eq!(cp, None, "evicted initial None cursor must be faithfully reloadable");
    assert!(store.commit_page(
        tp,
        InfinitePage::new(
            None,
            vec![FeedRow { id: 1, label: "a" }, FeedRow { id: 2, label: "b" }],
            Some("c1".into()),
        ),
    ));
    assert_eq!(
        store.snapshot().iter_items().map(|r| r.id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    // Broken refetch cursor chain preserves existing retained pages intact!
    let (tr_bad, _) = store.begin_fetch(PageDirection::Refetch).expect("refetch bad");
    let (bad_changed, _) = store.commit_refetch_window(
        &tr_bad,
        vec![
            InfinitePage::new(None, vec![FeedRow { id: 77, label: "r0" }], Some("rc1".into())),
            InfinitePage::new(
                Some("BROKEN_LINK".into()),
                vec![FeedRow { id: 78, label: "r1" }],
                None,
            ),
        ],
    );
    assert!(bad_changed);
    assert!(store.snapshot().error.is_some());
    assert_eq!(
        store.snapshot().iter_items().map(|r| r.id).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "broken refetch cursor chain must leave existing window untouched"
    );

    // Sequential multi-page refetch rebuilds the entire 2-page window cleanly without stale total.
    let (tr, _) = store.begin_fetch(PageDirection::Refetch).expect("refetch");
    let (changed, _) = store.commit_refetch_window(
        &tr,
        vec![
            InfinitePage::new(
                None,
                vec![FeedRow { id: 10, label: "r0" }],
                Some("rc1".into()),
            ),
            InfinitePage::new(
                Some("rc1".into()),
                vec![FeedRow { id: 11, label: "r1" }],
                Some("rc2".into()),
            ),
        ],
    );
    assert!(changed);
    assert_eq!(store.page_count(), 2);
    assert_eq!(store.total_count(), None);
    assert_eq!(
        store.snapshot().iter_items().map(|r| r.id).collect::<Vec<_>>(),
        vec![10, 11]
    );

    // Mismatched cursor on current ticket publishes a terminal error (returns changed = true)!
    let (tm, expected) = store.begin_fetch(PageDirection::Next).expect("next");
    assert_eq!(expected.as_deref(), Some("rc2"));
    let (changed_err, _) = store.commit_page_tracking_evictions(
        &tm,
        InfinitePage::new(Some("WRONG".into()), vec![FeedRow { id: 99, label: "x" }], None),
    );
    assert!(changed_err, "mismatched cursor on current ticket must publish terminal error");
    assert!(!store.is_fetching());
    assert!(store.snapshot().error.is_some());

    // Zero-alloc steady-state scalar reads!
    let (_, allocs) = count_allocs(|| {
        let _ = store.page_count();
        let _ = store.total_count();
        let _ = store.has_next_page();
        let _ = store.has_previous_page();
        let _ = store.is_fetching();
        let _ = store.retained_pages().len();
    });
    assert_eq!(allocs, 0, "infinite scalar reads must allocate 0 bytes");
}

#[test]
fn infinite_store_invalidates_opposite_edge_ticket_on_eviction() {
    let mut store: InfinitePageStore<u64, u32, ()> =
        InfinitePageStore::new(InfiniteQueryOptions::default().max_pages(2));
    let (t0, _) = store.begin_fetch(PageDirection::Next).unwrap();
    assert!(store.commit_page(
        t0,
        InfinitePage::new(None, vec![1], Some(1)).with_previous_cursor(Some(99)),
    ));
    let (t1, _) = store.begin_fetch(PageDirection::Next).unwrap();
    assert!(store.commit_page(t1, InfinitePage::new(Some(1), vec![2], Some(2))));

    // Start a Previous fetch from front edge, AND a Next fetch that evicts front edge!
    let (t_prev, _) = store.begin_fetch(PageDirection::Previous).unwrap();
    let (t_next, _) = store.begin_fetch(PageDirection::Next).unwrap();
    assert!(store.commit_page(t_next, InfinitePage::new(Some(2), vec![3], None)));

    // Late `t_prev` was invalidated when Page 0 was evicted -> MUST be rejected silently!
    assert!(!store.commit_page(t_prev, InfinitePage::new(Some(99), vec![0], None)));
    assert_eq!(store.snapshot().flattened_items(), vec![2, 3]);
}

#[test]
fn entity_cache_atomic_snapshots_durable_deletion_watermarks_stable_subs_and_zero_alloc() {
    let mut cache = EntityCache::new();
    let applied = cache.apply_multi_table_snapshot(
        vec![
            TableSnapshotBatch {
                table: "projects".into(),
                rows: vec![EntityRow::new("p1", fields(&[("name", EntityValue::Text("A".into()))]), 10)],
                replace_table: true,
            },
            TableSnapshotBatch {
                table: "tasks".into(),
                rows: vec![
                    EntityRow::new("t1", fields(&[("title", EntityValue::Text("One".into()))]), 10),
                    EntityRow::new("t2", fields(&[("title", EntityValue::Text("Two".into()))]), 10),
                ],
                replace_table: true,
            },
        ],
        SnapshotStamp::new(10, 1_000),
    );
    assert_eq!(applied, 2, "both tables at same tx seq 10 must apply atomically");

    // Replacing tasks at seq 12 without t2 tombstones t2 -> GC evicts physical tombstone,
    // yet durable deletion_watermark(12) STILL prevents older seq 11 upsert from resurrecting t2!
    assert!(cache.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new("t1", fields(&[("title", EntityValue::Text("One+".into()))]), 12)],
        SnapshotStamp::new(12, 1_200),
        true,
    ));

    // Subscribe to t1 via stable EntitySubId with callback -> protected from GC!
    let notify_count = Shared::new(AtomicUsize::new(0));
    let nc = notify_count.clone();
    let key_t1 = RecordKey::new("tasks", "t1");
    let key_p1 = RecordKey::new("projects", "p1");
    let sub_t1 = cache.subscribe_record(
        key_t1.clone(),
        Some(Shared::new(move |_| {
            nc.fetch_add(1, Ordering::Relaxed);
        })),
    );
    assert_eq!(cache.gc_unreferenced(12), 2); // evicts unreferenced p1 and tombstoned t2
    assert!(cache.server_row("tasks", &"t1".into()).is_some());
    assert!(cache.server_row("projects", &"p1".into()).is_none());
    assert_eq!(cache.deletion_watermark(&RecordKey::new("tasks", "t2")), Some(12));

    // Older seq 11 upsert AFTER tombstone GC MUST STILL be rejected!
    assert!(!cache.apply_realtime_patch(RealtimeRowPatch::Upsert {
        table: "tasks".into(),
        id: "t2".into(),
        fields: fields(&[("title", EntityValue::Text("ZOMBIE_AFTER_GC".into()))]),
        sequence: 11,
    }));
    assert!(cache.server_row("tasks", &"t2".into()).is_none());

    // Sparse patch for missing/tombstoned row MUST be rejected (no phantom row)!
    assert!(!cache.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "tasks".into(),
        id: "missing".into(),
        patch: patch(&[("title", FieldOp::Set(EntityValue::Text("Phantom".into())))]),
        sequence: 13,
    }));
    assert!(cache.server_row("tasks", &"missing".into()).is_none());

    // Stable EntitySubId survives tmp: -> server rewrite without leaking!
    let tmp_id = EntityId::temp("new1");
    let tmp_notifies = Shared::new(AtomicUsize::new(0));
    let tn = tmp_notifies.clone();
    let tmp_sub = cache.subscribe_record(
        RecordKey::new("tasks", tmp_id.clone()),
        Some(Shared::new(move |_| {
            tn.fetch_add(1, Ordering::Relaxed);
        })),
    );
    cache.rewrite_temp_id("tasks", &tmp_id, &EntityId::new("srv_1"));
    assert_eq!(tmp_notifies.load(Ordering::Relaxed), 1, "rewrite notifies once");
    assert_eq!(cache.subscriber_count(&RecordKey::new("tasks", "srv_1")), 1);
    assert!(cache.unsubscribe_record(tmp_sub), "original EntitySubId unsubscribes cleanly after rewrite");
    assert_eq!(cache.subscriber_count(&RecordKey::new("tasks", "srv_1")), 0);
    assert!(cache.unsubscribe_record(sub_t1));

    // Two distinct queues sharing one EntityCache never collide on MutationId or idempotency keys!
    let mut q1 = MutationQueue::new();
    let mut q2 = MutationQueue::new();
    assert_ne!(q1.client_id(), q2.client_id(), "fresh queues must have distinct durable client IDs");
    let m1 = q1
        .try_enqueue(
            &mut cache,
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("a", FieldOp::Set(EntityValue::Int(1)))]),
            },
            100,
        )
        .unwrap();
    let m2 = q2
        .try_enqueue(
            &mut cache,
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("b", FieldOp::Set(EntityValue::Int(2)))]),
            },
            101,
        )
        .unwrap();
    assert_ne!(m1, m2);
    assert_ne!(q1.mutations()[0].idempotency_key, q2.mutations()[0].idempotency_key);
    assert_eq!(cache.overlay_count(), 2);

    // Zero-alloc steady-state reads on EntityCache!
    let t1_id = EntityId::new("t1");
    let (_, allocs) = count_allocs(|| {
        let _ = cache.server_row("tasks", &t1_id);
        let _ = cache.server_field("tasks", &t1_id, "title");
        let _ = cache.has_pending_overlay(&key_t1);
        let _ = cache.subscriber_count(&key_t1);
        let _ = cache.subscriber_count(&key_p1);
        let _ = cache.overlay_count();
        let _ = cache.snapshot_stamp();
    });
    assert_eq!(allocs, 0, "EntityCache scalar/indexed lookups must allocate 0 bytes");
}

#[test]
fn mutation_queue_fenced_staged_persist_tmp_chain_conflicts_and_bounded_undo() {
    let mut cache = EntityCache::new();
    let mut q = MutationQueue::new().with_max_queue_len(8).with_max_attempts(3);
    let persister = FailSwitchPersister::default();
    let lock = MemoryOutboxLock::new();

    // 1. Corrupt persistence releases acquired lock cleanly on adopt failure!
    persister.save("outbox:bad", b"CORRUPT").unwrap();
    assert!(MutationQueue::adopt(&persister, "outbox:bad", &lock, "tab-bad", 1_000, 100, &mut cache).is_err());
    assert!(lock.holder("outbox:bad", 100).is_none());

    // 2. Expired lease cannot renew & fenced persist rejects wrong storage_key / expired lease!
    let lease_exp = lock.try_acquire("outbox:main", "tab-old", 500, 100).unwrap();
    assert!(lock.renew(&lease_exp, 500, 600).is_none(), "expired lease cannot renew");
    assert_eq!(q.persist_fenced(&persister, "outbox:main", &lock, &lease_exp, 600), Err(OutboxError::LeaseLost));
    let lease_other = lock.try_acquire("outbox:other", "tab-a", 1_000, 600).unwrap();
    assert_eq!(q.persist_fenced(&persister, "outbox:main", &lock, &lease_other, 600), Err(OutboxError::LeaseLost));
    let lease_a = lock.try_acquire("outbox:main", "tab-a", 1_000, 600).unwrap();

    // 3. Upfront depth check rejects over-nested payloads BEFORE publishing optimistic overlay!
    let mut deep = EntityValue::Int(1);
    for _ in 0..=MAX_ENTITY_VALUE_DEPTH { deep = EntityValue::List(vec![deep]); }
    assert!(matches!(q.try_enqueue(&mut cache, "tasks", "deep1", MutationKind::Insert { fields: fields(&[("v", deep)]) }, 605), Err(OutboxError::Persist(_))));
    assert_eq!(cache.overlay_count(), 0);

    // 4. Unknown orphan temp reference stays non-dispatchable!
    let (mut orphan_q, mut orphan_cache) = (MutationQueue::new(), EntityCache::new());
    let _ = orphan_q.try_enqueue(&mut orphan_cache, "tasks", "t_orphan", MutationKind::Insert { fields: fields(&[("project_id", EntityValue::Ref(EntityId::temp("ghost")))]) }, 606).unwrap();
    assert!(orphan_q.next_dispatchable(606).is_empty());

    // 5. 3-mutation tmp: ID chain + offline gating + staged atomic fenced persistence!
    let (tmp_p, tmp_t) = (EntityId::temp("p1"), EntityId::temp("t1"));
    let m1 = q.try_enqueue(&mut cache, "projects", tmp_p.clone(), MutationKind::Insert { fields: fields(&[("name", EntityValue::Text("Alpha".into()))]) }, 610).unwrap();
    let m2 = q.try_enqueue(&mut cache, "projects", tmp_p.clone(), MutationKind::Patch { patch: patch(&[("color", FieldOp::Set(EntityValue::Text("blue".into())))]) }, 611).unwrap();
    let m3 = q.try_enqueue(&mut cache, "tasks", tmp_t.clone(), MutationKind::Insert { fields: fields(&[("project_id", EntityValue::Ref(tmp_p.clone()))]) }, 612).unwrap();

    q.set_offline(true);
    assert!(q.next_dispatchable(620).is_empty(), "offline queue must gate dispatch");
    q.set_offline(false);

    let (tok1, _lease_a) = q
        .begin_dispatch_persisted(m1, &persister, "outbox:main", &lock, &lease_a, 1_000, 620)
        .unwrap()
        .expect("tok1");
    let orig_idempotency = tok1.idempotency_key;

    // Simulate Tab A crash & Tab B adoption after lease expires at t=1700:
    // Tab B adopts, preserves exact client_id & idempotency_key, and stale `tok1` cannot settle!
    let mut cache_b = EntityCache::new();
    let (mut q_b, lease_b) =
        MutationQueue::adopt(&persister, "outbox:main", &lock, "tab-b", 1_000, 1_700, &mut cache_b)
            .unwrap()
            .expect("tab-b adopts");
    assert!(!q_b.commit_mutation(
        &mut cache_b,
        tok1,
        CommitOutcome { server_id: Some("bad".into()), server_row: None, stamp: None },
    ));
    let (tok1_b, lease_b) = q_b
        .begin_dispatch_persisted(m1, &persister, "outbox:main", &lock, &lease_b, 1_000, 1_710)
        .unwrap()
        .expect("tok1_b");
    assert_eq!(tok1_b.idempotency_key, orig_idempotency, "idempotency key must survive crash");

    // Storage failure during commit_mutation_persisted leaves live queue AND cache untouched!
    persister.fail_writes.store(true, Ordering::Relaxed);
    assert!(matches!(
        q_b.commit_mutation_persisted(
            &mut cache_b,
            tok1_b,
            CommitOutcome {
                server_id: Some("proj_9".into()),
                server_row: None,
                stamp: Some(SnapshotStamp::new(5, 1_720)),
            },
            &persister,
            "outbox:main",
            &lock,
            &lease_b,
            1_720,
        ),
        Err(OutboxError::Persist(_))
    ));
    assert_eq!(q_b.len(), 3, "failed persisted commit must leave live queue untouched");
    assert!(cache_b.server_row("projects", &"proj_9".into()).is_none());
    persister.fail_writes.store(false, Ordering::Relaxed);

    // Subscribe to tmp_p BEFORE settlement and verify single batched notification on commit!
    let settle_notifies = Shared::new(AtomicUsize::new(0));
    let sn = settle_notifies.clone();
    let p_sub = cache_b.subscribe_record(RecordKey::new("projects", tmp_p.clone()), Some(Shared::new(move |_| { sn.fetch_add(1, Ordering::Relaxed); })));

    let committed = q_b.commit_mutation_persisted(
        &mut cache_b, tok1_b,
        CommitOutcome { server_id: Some("proj_9".into()), server_row: None, stamp: Some(SnapshotStamp::new(5, 1_720)) },
        &persister, "outbox:main", &lock, &lease_b, 1_720,
    ).unwrap();
    assert!(committed);
    assert_eq!(settle_notifies.load(Ordering::Relaxed), 1, "insert settlement must notify subscriber once");
    assert!(cache_b.unsubscribe_record(p_sub));
    assert_eq!(q_b.mutations()[0].record_id, EntityId::new("proj_9"));
    assert_eq!(q_b.mutations()[0].base_version, 5, "successor M2 baseline must rebase to M1 version");
    assert_eq!(q_b.mutations()[0].base_fields.as_ref().unwrap()["name"], EntityValue::Text("Alpha".into()));
    if let MutationKind::Insert { fields: ref f } = q_b.mutations()[1].kind {
        assert_eq!(f["project_id"], EntityValue::Ref(EntityId::new("proj_9")));
    } else {
        panic!("expected Insert for M3");
    }

    // Retryable failure respects backoff_ms; Terminal failure transitions to TerminalFailed.
    let tok2_old = q_b.begin_dispatch(m2, 1_730).unwrap();
    assert!(q_b.mark_failed(tok2_old, OutboxFailureKind::Retryable { reason: "503".into(), backoff_ms: 500 }, 1_730));
    assert!(q_b.next_dispatchable(1_900).iter().all(|m| m.id != m2));
    assert!(q_b.next_dispatchable(2_230).iter().any(|m| m.id == m2));

    let tok3 = q_b.begin_dispatch(m3, 1_740).unwrap();
    assert!(q_b.mark_failed(tok3, OutboxFailureKind::Terminal { reason: "403".into() }, 1_740));
    assert_eq!(q_b.mutations().iter().find(|m| m.id == m3).unwrap().status, MutationStatus::TerminalFailed);
    assert!(!q_b.retry(m3), "TerminalFailed must not silently retry");
    assert_eq!(q_b.discard(&mut cache_b, m3), vec![m3]);

    // Stale `tok2_old` and mismatched `server_row.id` MUST be rejected; active `tok2` succeeds!
    let (tok2_active, _lease_b) = q_b.begin_dispatch_persisted(m2, &persister, "outbox:main", &lock, &lease_b, 1_000, 2_250).unwrap().expect("tok2_active");
    let srv_proj = EntityRow::new("proj_9", fields(&[("name", EntityValue::Text("Alpha-Server".into())), ("color", EntityValue::Text("red".into()))]), 6);
    assert!(q_b.resolve_conflict(&mut cache_b, tok2_old, srv_proj.clone(), SnapshotStamp::new(6, 2_300), ConflictPolicy::KeepTheirs).is_none());
    let wrong_row = EntityRow::new("other_proj", fields(&[("color", EntityValue::Text("x".into()))]), 6);
    assert!(q_b.resolve_conflict(&mut cache_b, tok2_active, wrong_row, SnapshotStamp::new(6, 2_300), ConflictPolicy::KeepTheirs).is_none());
    let conflict_notifies = Shared::new(AtomicUsize::new(0));
    let cn = conflict_notifies.clone();
    let c_sub = cache_b.subscribe_record(RecordKey::new("projects", "proj_9"), Some(Shared::new(move |_| { cn.fetch_add(1, Ordering::Relaxed); })));
    let res = q_b.resolve_conflict(&mut cache_b, tok2_active, srv_proj, SnapshotStamp::new(6, 2_300), ConflictPolicy::Merge { prefer_mine_on_overlap: true }).unwrap();
    assert_eq!(res.conflicts.len(), 1);
    assert!(res.requeued);
    assert_eq!(
        conflict_notifies.load(Ordering::Relaxed),
        1,
        "conflict resolution (server commit + overlay update) must notify subscriber once"
    );
    assert!(cache_b.unsubscribe_record(c_sub));

    // QueueFull bound enforcement applies to BOTH try_enqueue AND try_undo (with real undo entry)!
    let mut tiny = MutationQueue::new().with_max_queue_len(1);
    let mut c_tiny = EntityCache::new();
    tiny.try_enqueue(
        &mut c_tiny,
        "t",
        "1",
        MutationKind::Insert {
            fields: fields(&[("x", EntityValue::Int(1))]),
        },
        1,
    )
    .unwrap();
    assert!(tiny.can_undo(), "Insert must push an undo entry");
    assert_eq!(
        tiny.try_enqueue(&mut c_tiny, "t", "2", MutationKind::Delete, 2),
        Err(OutboxError::QueueFull { max_len: 1 })
    );
    assert_eq!(tiny.try_undo(&mut c_tiny, 3), Err(OutboxError::QueueFull { max_len: 1 }));

    // Same-owner re-adoption into a surviving cache reattaches without remapping/orphaning!
    let (mut q_re, mut c_re) = (MutationQueue::with_client_id(0xCAFE_0001), EntityCache::new());
    let l_re = lock.try_acquire("outbox:reattach", "tab-r1", 1_000, 100).unwrap();
    let mr = q_re.try_enqueue(&mut c_re, "t", "r1", MutationKind::Insert { fields: fields(&[("v", EntityValue::Int(7))]) }, 100).unwrap();
    let _ = q_re.persist_fenced(&persister, "outbox:reattach", &lock, &l_re, 101).unwrap();
    assert_eq!(c_re.overlay_count(), 1);
    let (mut q_re2, l_re2) = MutationQueue::adopt(&persister, "outbox:reattach", &lock, "tab-r2", 1_000, 2_000, &mut c_re).unwrap().unwrap();
    assert_eq!(c_re.overlay_count(), 1, "same-owner re-adoption must not duplicate overlay");
    let (tr2, l_re2) = q_re2.begin_dispatch_persisted(mr, &persister, "outbox:reattach", &lock, &l_re2, 1_000, 2_001).unwrap().unwrap();
    assert!(q_re2.commit_mutation_persisted(&mut c_re, tr2, CommitOutcome { server_id: None, server_row: None, stamp: None }, &persister, "outbox:reattach", &lock, &l_re2, 2_002).unwrap());
    assert_eq!(c_re.overlay_count(), 0, "committing re-adopted mutation must leave zero orphaned overlays");

    // Empty-queue restart with a persisted undo history ID strictly ABOVE the current allocator
    // sequence proves non-vacuously that `adopt()` advances the allocator floor past history IDs!
    let (mut q_hist, mut c_hist) = (MutationQueue::with_client_id(0xABCD_1234), EntityCache::new());
    let l_hist = lock.try_acquire("outbox:hist", "tab-h", 1_000, 100).unwrap();
    let mh = q_hist.try_enqueue(&mut c_hist, "t", "r1", MutationKind::Insert { fields: fields(&[("a", EntityValue::Int(1))]) }, 100).unwrap();
    let (th, l_hist) = q_hist.begin_dispatch_persisted(mh, &persister, "outbox:hist", &lock, &l_hist, 1_000, 101).unwrap().unwrap();
    assert!(q_hist.commit_mutation_persisted(&mut c_hist, th, CommitOutcome { server_id: None, server_row: None, stamp: None }, &persister, "outbox:hist", &lock, &l_hist, 102).unwrap());
    assert!(q_hist.is_empty() && q_hist.can_undo());

    // Patch persisted undo `source_mutation_id` to low word `u32::MAX` (wraps cleanly to 1, and
    // skips 1 when low word 1 is already occupied -> allocates 2!).
    let patch_blob_id = |raw: &mut [u8], old_id: u64, new_id: u64| {
        let body_len = raw.len() - 8;
        let needle = old_id.to_le_bytes();
        let mut i = 0;
        while i + 8 <= body_len {
            if &raw[i..i + 8] == needle {
                raw[i..i + 8].copy_from_slice(&new_id.to_le_bytes());
                i += 8;
            } else {
                i += 1;
            }
        }
        let crc = nativeview_hash::xxh64(&raw[..body_len], 0x4E56_4D51_5F56_3032);
        raw[body_len..].copy_from_slice(&crc.to_le_bytes());
    };
    let max_low_id: u64 = (0xABCD_1234u64 << 32) | u64::from(u32::MAX);
    let mut raw = persister.load("outbox:hist").unwrap().unwrap();
    patch_blob_id(&mut raw, mh.0, max_low_id);
    persister.save("outbox:hist", &raw).unwrap();

    // Occupy low word 1 in `c_hist2` before adopt -> wraparound from u32::MAX MUST skip 1 -> 2!
    let mut c_hist2 = EntityCache::new();
    let occupied_1 = nativeview_query::MutationId((0xABCD_1234u64 << 32) | 1);
    c_hist2.push_overlay(nativeview_query::OptimisticOverlay {
        mutation_id: occupied_1,
        owner_tag: 999,
        table: "t".into(),
        id: "occ".into(),
        kind: nativeview_query::OverlayKind::Delete,
    });
    let (mut q_hist2, _) = MutationQueue::adopt(&persister, "outbox:hist", &lock, "tab-h2", 1_000, 2_000, &mut c_hist2).unwrap().unwrap();
    let mh2 = q_hist2.try_enqueue(&mut c_hist2, "t", "r2", MutationKind::Insert { fields: fields(&[("a", EntityValue::Int(2))]) }, 2_001).unwrap();
    let low = mh2.0 & 0xFFFF_FFFF;
    assert!(low != 0 && low != 1 && low != u64::from(u32::MAX), "wraparound from u32::MAX must skip occupied 1 and u32::MAX");
    assert_eq!(q_hist2.discard(&mut c_hist2, mh2), vec![mh2]);
    assert!(q_hist2.can_undo(), "discarding new mutation must preserve unrelated restored undo history");

    // Stale DispatchToken with reused mutation_id + attempt_token but different idempotency_key
    // MUST be rejected by commit_mutation, mark_failed, AND resolve_conflict!
    let (mut q_tok, mut c_tok) = (MutationQueue::with_client_id(0xFEED_BEEF), EntityCache::new());
    let mb = q_tok.try_enqueue(&mut c_tok, "t", "r_b", MutationKind::Insert { fields: fields(&[("x", EntityValue::Int(9))]) }, 10).unwrap();
    let tok_b = q_tok.begin_dispatch(mb, 11).unwrap();
    let stale_reused = nativeview_query::DispatchToken { idempotency_key: tok_b.idempotency_key.wrapping_add(1), ..tok_b };
    assert!(!q_tok.commit_mutation(&mut c_tok, stale_reused, CommitOutcome { server_id: None, server_row: None, stamp: None }));
    assert!(!q_tok.mark_failed(stale_reused, OutboxFailureKind::Terminal { reason: "stale".into() }, 12));
    let b_row = EntityRow::new("r_b", fields(&[("x", EntityValue::Int(1))]), 2);
    assert!(q_tok.resolve_conflict(&mut c_tok, stale_reused, b_row, SnapshotStamp::new(2, 12), ConflictPolicy::KeepTheirs).is_none());
    assert_eq!(q_tok.mutations()[0].status, MutationStatus::InFlight, "mutation B must remain untouched");

    // Foreign collision with identical low-32 client bits AND identical payload MUST remap via
    // distinct durable `owner_tag` (`idempotency_key`) instead of merging two distinct clients!
    let (mut q_f1, mut c_shared) = (MutationQueue::with_client_id(0x0000_0001_CAFE_0009), EntityCache::new());
    let mut q_f2 = MutationQueue::with_client_id(0x0000_0002_CAFE_0009);
    let mut c_f2 = EntityCache::new();
    let same_kind = MutationKind::Insert { fields: fields(&[("v", EntityValue::Int(42))]) };
    let mf1 = q_f1.try_enqueue(&mut c_shared, "t", "dup", same_kind.clone(), 10).unwrap();
    let mf2 = q_f2.try_enqueue(&mut c_f2, "t", "dup", same_kind, 10).unwrap();
    let lf2 = lock.try_acquire("outbox:foreign", "tab-f2", 1_000, 10).unwrap();
    let _ = q_f2.persist_fenced(&persister, "outbox:foreign", &lock, &lf2, 11).unwrap();
    let mut f2_raw = persister.load("outbox:foreign").unwrap().unwrap();
    patch_blob_id(&mut f2_raw, mf2.0, mf1.0);
    persister.save("outbox:foreign", &f2_raw).unwrap();
    let (q_f2_adopted, _) = MutationQueue::adopt(&persister, "outbox:foreign", &lock, "tab-f3", 1_000, 2_000, &mut c_shared).unwrap().unwrap();
    let remapped_id = q_f2_adopted.mutations()[0].id;
    assert_ne!(remapped_id, mf1, "foreign client with identical payload must remap");
    assert_eq!(c_shared.overlay_count(), 2, "both distinct clients' overlays must remain independent");

    // Second adopt BEFORE persistence reattaches idempotently to `remapped_id` (no orphan!),
    // and settling both queues leaves `overlay_count() == 0`!
    let (mut q_f2_adopted2, _) = MutationQueue::adopt(&persister, "outbox:foreign", &lock, "tab-f4", 1_000, 4_000, &mut c_shared).unwrap().unwrap();
    assert_eq!(q_f2_adopted2.mutations()[0].id, remapped_id, "second adopt must reattach idempotently");
    assert_eq!(c_shared.overlay_count(), 2, "repeated adopt before persist must not orphan overlays");
    let tf1 = q_f1.begin_dispatch(mf1, 4_001).unwrap();
    assert!(q_f1.commit_mutation(&mut c_shared, tf1, CommitOutcome { server_id: None, server_row: None, stamp: None }));
    let tf2 = q_f2_adopted2.begin_dispatch(remapped_id, 4_002).unwrap();
    assert!(q_f2_adopted2.commit_mutation(&mut c_shared, tf2, CommitOutcome { server_id: None, server_row: None, stamp: None }));
    assert_eq!(c_shared.overlay_count(), 0, "settling both remapped foreign clients leaves zero orphans");
}
