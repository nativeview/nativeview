//! Outbox / `EntityStore` lock-free recomputation, `outbox_dirty` completeness, and flusher 401
//! deduplication & storm-suppression regression tests.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_query::{
    run_outbox_flusher, CommitOutcome, ConflictPolicy, DispatchResult, DispatchToken,
    EntityDirtyBatch, EntityId, EntityRecord, EntityRow, EntityStore, EntityValue, FieldOp,
    ManualClock, MutationKind, OutboxDispatcher, OutboxFailureKind, OutboxFlushConfig,
    QueuedMutation, Shared, SleepHandle, SnapshotStamp, TerminalFailurePolicy, UnauthorizedEvent,
};
use nativeview_rpc::BoxFuture;

use crate::{patch, task, Task};

struct PendingOp {
    result: Arc<Mutex<Option<DispatchResult>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl PendingOp {
    fn resolve(&self, res: DispatchResult) {
        *self.result.lock().expect("result lock") = Some(res);
        if let Some(w) = self.waker.lock().expect("waker lock").take() {
            w.wake();
        }
    }
}

struct ManualFut {
    result: Arc<Mutex<Option<DispatchResult>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Future for ManualFut {
    type Output = DispatchResult;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<DispatchResult> {
        if let Some(res) = self.result.lock().expect("result lock").take() {
            return Poll::Ready(res);
        }
        *self.waker.lock().expect("waker lock") = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[derive(Default)]
struct TestDispatcher {
    scripted: Mutex<VecDeque<DispatchResult>>,
    pending: Mutex<VecDeque<Arc<PendingOp>>>,
    dispatched: Mutex<Vec<EntityId>>,
    manual: AtomicBool,
}

impl TestDispatcher {
    fn scripted(results: impl IntoIterator<Item = DispatchResult>) -> Arc<Self> {
        Arc::new(Self {
            scripted: Mutex::new(results.into_iter().collect()),
            pending: Mutex::new(VecDeque::new()),
            dispatched: Mutex::new(Vec::new()),
            manual: AtomicBool::new(false),
        })
    }

    fn manual() -> Arc<Self> {
        Arc::new(Self {
            scripted: Mutex::new(VecDeque::new()),
            pending: Mutex::new(VecDeque::new()),
            dispatched: Mutex::new(Vec::new()),
            manual: AtomicBool::new(true),
        })
    }

    fn pop_pending(&self) -> Option<Arc<PendingOp>> {
        self.pending.lock().expect("pending lock").pop_front()
    }

    fn dispatched_count(&self) -> usize {
        self.dispatched.lock().expect("dispatched lock").len()
    }
}

impl OutboxDispatcher for TestDispatcher {
    fn dispatch<'a>(
        &'a self,
        mutation: QueuedMutation,
        _token: DispatchToken,
    ) -> BoxFuture<'a, DispatchResult> {
        self.dispatched
            .lock()
            .expect("dispatched lock")
            .push(mutation.record_id);
        if !self.manual.load(Ordering::Acquire)
            && let Some(res) = self.scripted.lock().expect("scripted lock").pop_front()
        {
            return Box::pin(async move { res });
        }
        let result = Arc::new(Mutex::new(None));
        let waker = Arc::new(Mutex::new(None));
        self.pending
            .lock()
            .expect("pending lock")
            .push_back(Arc::new(PendingOp {
                result: Arc::clone(&result),
                waker: Arc::clone(&waker),
            }));
        Box::pin(ManualFut { result, waker })
    }
}

fn noop_sleep() -> SleepHandle {
    SleepHandle::new(|_ms| Box::pin(core::future::pending()))
}

#[test]
fn reentrant_typed_patch_never_deadlocks_on_outbox_or_clear() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(task("t1", "Main", false), 1);
    store.upsert_record(task("t2", "Peer", false), 1);

    let patch_runs = Arc::new(AtomicUsize::new(0));
    let runs_cb = Arc::clone(&patch_runs);
    let st_for_patch = store.clone();
    let _opt = store.apply_optimistic(|tx| {
        tx.patch_record::<Task>("t1", move |t| {
            runs_cb.fetch_add(1, Ordering::Relaxed);
            let peer = st_for_patch.get_record::<Task>("t2");
            if let Some(p) = peer {
                t.title = format!("{}|{}", t.title, p.title);
            }
            t.done = true;
        });
    });
    assert_eq!(store.get_record::<Task>("t1").unwrap().title, "Main|Peer");

    // 1. `enqueue_outbox` + `undo` + `redo` + `discard_mutation` with active re-entrant patch.
    let m1 = store
        .enqueue_outbox(
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("title", FieldOp::Set(EntityValue::Text("Queued".into())))]),
            },
        )
        .unwrap();
    let m_undo = store.undo().unwrap().expect("undo enqueues inverse");
    let m_redo = store.redo().unwrap().expect("redo enqueues forward");
    let _ = store.discard_mutation(m1);
    let _ = store.discard_mutation(m_undo);
    let _ = store.discard_mutation(m_redo);
    assert!(store.outbox_summary().is_idle());

    // 2. `settle_outbox_commit` via flusher with active re-entrant patch on `"t1"`.
    let _m2 = store
        .enqueue_outbox(
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("title", FieldOp::Set(EntityValue::Text("Committed".into())))]),
            },
        )
        .unwrap();
    let disp = TestDispatcher::scripted([DispatchResult::Committed(CommitOutcome {
        server_id: None,
        server_row: None,
        stamp: Some(SnapshotStamp::new(2, 1_100)),
    })]);
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    {
        let mut flusher = std::pin::pin!(run_outbox_flusher(
            store.clone(),
            disp,
            noop_sleep(),
            OutboxFlushConfig::default(),
            None,
        ));
        assert!(flusher.as_mut().poll(&mut cx).is_pending());
    }
    assert!(store.outbox_summary().is_idle());

    // 3. `store.clear()` discards deferred jobs rather than folding overlays about to be deleted.
    let _m3 = store
        .enqueue_outbox(
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("title", FieldOp::Set(EntityValue::Text("BeforeClear".into())))]),
            },
        )
        .unwrap();
    let runs_before_clear = patch_runs.load(Ordering::Relaxed);
    store.clear();
    assert_eq!(patch_runs.load(Ordering::Relaxed), runs_before_clear);
    assert!(store.get_record::<Task>("t1").is_none());
}

#[test]
fn every_outbox_transition_marks_outbox_dirty_record_dirty_and_wakes_outside_lock() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    store.upsert_record(task("t1", "V1", false), 5);

    let wakes = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    let st_cb = store.clone();
    let _tok = store.set_wake_callback(Shared::new(move || {
        let _ = st_cb.outbox_summary();
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));
    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);

    let assert_dirty =
        |dirty: &mut EntityDirtyBatch, label: &str, expect_t1: bool, wakes_before: usize| {
            assert!(
                wakes.load(Ordering::Relaxed) > wakes_before,
                "{label}: wake_cb must fire"
            );
            store.drain_dirty(dirty);
            assert!(dirty.outbox_dirty, "{label}: outbox_dirty must be true");
            if expect_t1 {
                assert!(
                    dirty
                        .dirty_records
                        .iter()
                        .any(|(tbl, id, _)| tbl == "tasks" && id.as_str() == "t1"),
                    "{label}: affected record (tasks, t1) must be dirty"
                );
            }
        };

    let w = wakes.load(Ordering::Relaxed);
    store.set_offline(true);
    assert_dirty(&mut dirty, "set_offline(true)", false, w);
    let w = wakes.load(Ordering::Relaxed);
    store.set_offline(false);
    assert_dirty(&mut dirty, "set_offline(false)", false, w);

    let w = wakes.load(Ordering::Relaxed);
    let m1 = store
        .enqueue_outbox(
            "tasks",
            "t1",
            MutationKind::Patch {
                patch: patch(&[("title", FieldOp::Set(EntityValue::Text("V2".into())))]),
            },
        )
        .unwrap();
    assert_dirty(&mut dirty, "enqueue_outbox", true, w);

    let disp = TestDispatcher::manual();
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let w_cancel = {
        let w = wakes.load(Ordering::Relaxed);
        let mut flusher = std::pin::pin!(run_outbox_flusher(
            store.clone(),
            disp.clone(),
            noop_sleep(),
            OutboxFlushConfig::default().with_conflict_policy(ConflictPolicy::KeepMine),
            None,
        ));
        assert!(flusher.as_mut().poll(&mut cx).is_pending());
        assert_dirty(&mut dirty, "begin_next_outbox_dispatch", true, w);
        wakes.load(Ordering::Relaxed)
    };
    assert_dirty(&mut dirty, "cancel_outbox_in_flight", true, w_cancel);
    while disp.pop_pending().is_some() {}

    let mut flusher = std::pin::pin!(run_outbox_flusher(
        store.clone(),
        disp.clone(),
        noop_sleep(),
        OutboxFlushConfig::default()
            .with_conflict_policy(ConflictPolicy::KeepMine)
            .with_terminal_failure_policy(TerminalFailurePolicy::RetainForUser),
        None,
    ));
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    store.drain_dirty(&mut dirty);

    let op1 = disp.pop_pending().unwrap();
    let w = wakes.load(Ordering::Relaxed);
    op1.resolve(DispatchResult::Failed(OutboxFailureKind::Retryable {
        reason: "503".into(),
        backoff_ms: 5_000,
    }));
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_dirty(&mut dirty, "settle_outbox_failure", true, w);

    let w = wakes.load(Ordering::Relaxed);
    assert!(store.retry_mutation(m1));
    assert_dirty(&mut dirty, "retry_mutation", true, w);

    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    store.drain_dirty(&mut dirty);
    let op2 = disp.pop_pending().unwrap();
    let w = wakes.load(Ordering::Relaxed);
    op2.resolve(DispatchResult::Unauthorized);
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_dirty(&mut dirty, "settle_outbox_unauthorized", true, w);

    let w = wakes.load(Ordering::Relaxed);
    assert_eq!(store.retry_all_failed(), 1);
    assert_dirty(&mut dirty, "retry_all_failed", true, w);

    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    store.drain_dirty(&mut dirty);
    let op3 = disp.pop_pending().unwrap();
    let w = wakes.load(Ordering::Relaxed);
    // KeepMine with stale/rejected server_row (v1 < v5) must still mark (tasks, t1) dirty!
    op3.resolve(DispatchResult::Conflict {
        server_row: EntityRow::new("t1", task("t1", "Stale", false).to_fields(), 1),
        stamp: SnapshotStamp::new(1, 900),
    });
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_dirty(&mut dirty, "settle_outbox_conflict(KeepMine stale)", true, w);
}

#[test]
fn outbox_flusher_401_deduplicates_and_suppresses_storm() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    for i in 1..=5 {
        let _ = store
            .enqueue_outbox(
                "tasks",
                format!("r{i}"),
                MutationKind::Insert {
                    fields: task(&format!("r{i}"), "Item", false).to_fields(),
                },
            )
            .unwrap();
    }

    let unauth_events: Arc<Mutex<Vec<UnauthorizedEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let ue = Arc::clone(&unauth_events);
    let disp = TestDispatcher::manual();
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let mut flusher = std::pin::pin!(run_outbox_flusher(
        store.clone(),
        disp.clone(),
        noop_sleep(),
        OutboxFlushConfig::default().with_max_concurrent_records(3),
        Some(Shared::new(move |ev| {
            ue.lock().unwrap().push(ev);
        })),
    ));

    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_eq!(disp.dispatched_count(), 3);
    for _ in 0..3 {
        disp.pop_pending()
            .unwrap()
            .resolve(DispatchResult::Unauthorized);
    }
    assert!(flusher.as_mut().poll(&mut cx).is_pending());

    assert_eq!(
        unauth_events.lock().unwrap().len(),
        1,
        "3 concurrent 401s must invoke on_unauthorized exactly ONCE"
    );
    assert_eq!(
        disp.dispatched_count(),
        3,
        "remaining pending records must NOT be dispatched in a 401 storm"
    );

    // Enqueueing another mutation while paused on 401 must NOT resume dispatching.
    let _ = store
        .enqueue_outbox(
            "tasks",
            "r6",
            MutationKind::Insert {
                fields: task("r6", "Extra", false).to_fields(),
            },
        )
        .unwrap();
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_eq!(disp.dispatched_count(), 3);

    // `retry_all_failed()` lifts the 401 pause and drains all remaining records cleanly.
    assert_eq!(store.retry_all_failed(), 3);
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_eq!(disp.dispatched_count(), 6);
    for _ in 0..3 {
        disp.pop_pending()
            .unwrap()
            .resolve(DispatchResult::Committed(CommitOutcome {
                server_id: None,
                server_row: None,
                stamp: None,
            }));
    }
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    for _ in 0..3 {
        disp.pop_pending()
            .unwrap()
            .resolve(DispatchResult::Committed(CommitOutcome {
                server_id: None,
                server_row: None,
                stamp: None,
            }));
    }
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert!(store.outbox_summary().is_idle());
    assert_eq!(unauth_events.lock().unwrap().len(), 1);
}
