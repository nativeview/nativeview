//! Deterministic, zero-sleep tests for event-driven `run_outbox_flusher`:
//! offline gating, exact backoff wakeup scheduling, `max_concurrent_records` + per-record FIFO,
//! `RetainForUser` vs `AutoRollback` terminal failure (with `tmp:` dependent cascade),
//! `clear_epoch` race guard, 401 unauthorized propagation without spin-looping, and cancellation
//! safety.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Wake;

use nativeview_query::{
    run_outbox_flusher, CommitOutcome, DispatchResult, DispatchToken, EntityId, EntityStore,
    EntityValue, FieldMap, FieldOp, FieldPatch, ManualClock, MutationKind, MutationQueue,
    MutationStatus, OutboxDispatcher, OutboxFailureKind, OutboxFlushConfig, QueryClient,
    QueryClientConfig, QueuedMutation, Shared, SleepHandle, SnapshotStamp, TerminalFailurePolicy,
    UnauthorizedEvent, UnauthorizedSource,
};
use nativeview_rpc::{BoxFuture, CborCodec};

use crate::ScriptedTransport;

struct CountingWaker {
    wakes: AtomicUsize,
}

impl CountingWaker {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            wakes: AtomicUsize::new(0),
        })
    }

    fn count(&self) -> usize {
        self.wakes.load(Ordering::Acquire)
    }
}

impl Wake for CountingWaker {
    fn wake(self: Arc<Self>) {
        self.wakes.fetch_add(1, Ordering::Release);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wakes.fetch_add(1, Ordering::Release);
    }
}

#[derive(Default)]
struct SleepEntry {
    delay_ms: u32,
    done: bool,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
struct MockSleepController {
    entries: Arc<Mutex<Vec<Arc<Mutex<SleepEntry>>>>>,
}

impl MockSleepController {
    fn handle(&self) -> SleepHandle {
        let entries = Arc::clone(&self.entries);
        SleepHandle::new(move |ms| {
            let entry = Arc::new(Mutex::new(SleepEntry {
                delay_ms: ms,
                done: false,
                waker: None,
            }));
            entries.lock().expect("entries lock").push(Arc::clone(&entry));
            Box::pin(MockSleepFut { entry })
        })
    }

    fn requested_delays(&self) -> Vec<u32> {
        self.entries
            .lock()
            .expect("entries lock")
            .iter()
            .map(|e| e.lock().expect("entry lock").delay_ms)
            .collect()
    }

    fn complete_next(&self) -> bool {
        let next = self
            .entries
            .lock()
            .expect("entries lock")
            .iter()
            .find(|e| !e.lock().expect("entry lock").done)
            .cloned();
        let Some(entry) = next else {
            return false;
        };
        let waker = {
            let mut g = entry.lock().expect("entry lock");
            g.done = true;
            g.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
        true
    }
}

struct MockSleepFut {
    entry: Arc<Mutex<SleepEntry>>,
}

impl Future for MockSleepFut {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut g = self.entry.lock().expect("entry lock");
        if g.done {
            Poll::Ready(())
        } else {
            g.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

struct PendingDispatch {
    mutation: QueuedMutation,
    result: Arc<Mutex<Option<DispatchResult>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl PendingDispatch {
    fn resolve(&self, res: DispatchResult) {
        *self.result.lock().expect("result lock") = Some(res);
        if let Some(w) = self.waker.lock().expect("waker lock").take() {
            w.wake();
        }
    }
}

#[derive(Default)]
struct ControlledDispatcher {
    scripted: Mutex<VecDeque<DispatchResult>>,
    pending: Mutex<VecDeque<Arc<PendingDispatch>>>,
    seen: Mutex<Vec<(String, EntityId, u64)>>,
    hold_pending: AtomicBool,
}

impl ControlledDispatcher {
    fn new_scripted(results: impl IntoIterator<Item = DispatchResult>) -> Arc<Self> {
        Arc::new(Self {
            scripted: Mutex::new(results.into_iter().collect()),
            pending: Mutex::new(VecDeque::new()),
            seen: Mutex::new(Vec::new()),
            hold_pending: AtomicBool::new(false),
        })
    }

    fn new_manual() -> Arc<Self> {
        Arc::new(Self {
            scripted: Mutex::new(VecDeque::new()),
            pending: Mutex::new(VecDeque::new()),
            seen: Mutex::new(Vec::new()),
            hold_pending: AtomicBool::new(true),
        })
    }

    fn pop_pending(&self) -> Option<Arc<PendingDispatch>> {
        self.pending.lock().expect("pending lock").pop_front()
    }

    fn pending_len(&self) -> usize {
        self.pending.lock().expect("pending lock").len()
    }

    fn seen_count(&self) -> usize {
        self.seen.lock().expect("seen lock").len()
    }
}

struct ManualDispatchFut {
    result: Arc<Mutex<Option<DispatchResult>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Future for ManualDispatchFut {
    type Output = DispatchResult;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<DispatchResult> {
        if let Some(res) = self.result.lock().expect("result lock").take() {
            return Poll::Ready(res);
        }
        *self.waker.lock().expect("waker lock") = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl OutboxDispatcher for ControlledDispatcher {
    fn dispatch<'a>(
        &'a self,
        mutation: QueuedMutation,
        token: DispatchToken,
    ) -> BoxFuture<'a, DispatchResult> {
        self.seen.lock().expect("seen lock").push((
            mutation.table.clone(),
            mutation.record_id.clone(),
            token.idempotency_key,
        ));
        if !self.hold_pending.load(Ordering::Acquire)
            && let Some(res) = self.scripted.lock().expect("scripted lock").pop_front()
        {
            return Box::pin(async move { res });
        }
        let result = Arc::new(Mutex::new(None));
        let waker = Arc::new(Mutex::new(None));
        let entry = Arc::new(PendingDispatch {
            mutation,
            result: Arc::clone(&result),
            waker: Arc::clone(&waker),
        });
        self.pending.lock().expect("pending lock").push_back(entry);
        Box::pin(ManualDispatchFut { result, waker })
    }
}

fn fields(pairs: &[(&str, EntityValue)]) -> FieldMap {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn patch(pairs: &[(&str, FieldOp)]) -> FieldPatch {
    pairs
        .iter()
        .map(|(k, op)| ((*k).to_owned(), op.clone()))
        .collect()
}

#[test]
fn flusher_offline_gating_exponential_backoff_exact_wakeup_and_tmp_chain() {
    let clock = Shared::new(ManualClock::new(1_000));
    let store = EntityStore::with_clock(clock.clone());
    let sleep_ctrl = MockSleepController::default();

    // 1. Start offline: enqueue tmp project insert + dependent task insert.
    store.set_offline(true);
    let tmp_p = EntityId::temp("p1");
    let _m1 = store
        .enqueue_outbox(
            "projects",
            tmp_p.clone(),
            MutationKind::Insert {
                fields: fields(&[("name", EntityValue::Text("Alpha".into()))]),
            },
        )
        .unwrap();
    let _m2 = store
        .enqueue_outbox(
            "tasks",
            EntityId::temp("t1"),
            MutationKind::Insert {
                fields: fields(&[("project_id", EntityValue::Ref(tmp_p.clone()))]),
            },
        )
        .unwrap();

    // Script: first attempt for m1 fails retryably with 500ms backoff, second commits with server_id,
    // then dependent m2 unlocks automatically and commits!
    let dispatcher = ControlledDispatcher::new_scripted([
        DispatchResult::Failed(OutboxFailureKind::Retryable {
            reason: "503".into(),
            backoff_ms: 500,
        }),
        DispatchResult::Committed(CommitOutcome {
            server_id: Some(EntityId::new("proj_1")),
            server_row: None,
            stamp: Some(SnapshotStamp::new(1, 1_500)),
        }),
        DispatchResult::Committed(CommitOutcome {
            server_id: Some(EntityId::new("task_1")),
            server_row: None,
            stamp: Some(SnapshotStamp::new(2, 1_500)),
        }),
    ]);

    let waker_state = CountingWaker::new();
    let waker = Waker::from(Arc::clone(&waker_state));
    let mut cx = Context::from_waker(&waker);
    let mut flusher = std::pin::pin!(run_outbox_flusher(
        store.clone(),
        dispatcher.clone(),
        sleep_ctrl.handle(),
        OutboxFlushConfig::default(),
        None,
    ));

    // Offline poll: 0 dispatches AND 0 sleep timers armed!
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_eq!(dispatcher.seen_count(), 0);
    assert!(sleep_ctrl.requested_delays().is_empty());

    // Going online wakes the flusher via outbox_wake_cb!
    let wakes_before = waker_state.count();
    store.set_offline(false);
    assert!(waker_state.count() > wakes_before);

    // Poll runs m1 -> gets Retryable(500ms) -> arms ONE exact 500ms sleep timer!
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert_eq!(dispatcher.seen_count(), 1);
    assert_eq!(sleep_ctrl.requested_delays(), vec![500]);
    assert_eq!(store.outbox_summary().failed, 1);
    assert_eq!(store.record_error("projects", "tmp:p1").as_deref(), Some("503"));

    // Advance clock by 500ms and fire the timer -> m1 commits `proj_1`, immediately unlocking m2!
    clock.advance(500);
    assert!(sleep_ctrl.complete_next());
    assert!(flusher.as_mut().poll(&mut cx).is_pending());

    assert_eq!(dispatcher.seen_count(), 3);
    assert!(store.outbox_summary().is_idle());
    assert_eq!(store.resolve_id(&tmp_p), EntityId::new("proj_1"));
    assert_eq!(
        store.effective_row("tasks", &EntityId::new("task_1")).unwrap().fields["project_id"],
        EntityValue::Ref(EntityId::new("proj_1"))
    );
}

#[test]
fn flusher_terminal_failure_retain_vs_auto_rollback_and_cascade() {
    let clock = Shared::new(ManualClock::new(1_000));
    let sleep_ctrl = MockSleepController::default();

    // Case A: RetainForUser preserves overlay & error until explicit `discard_terminal_failed()`.
    let store_retain = EntityStore::with_clock(clock.clone());
    let tmp_a = EntityId::temp("a1");
    let _ = store_retain
        .enqueue_outbox(
            "projects",
            tmp_a.clone(),
            MutationKind::Insert {
                fields: fields(&[("name", EntityValue::Text("Draft A".into()))]),
            },
        )
        .unwrap();
    let _ = store_retain
        .enqueue_outbox(
            "tasks",
            "t_dep",
            MutationKind::Insert {
                fields: fields(&[("project_id", EntityValue::Ref(tmp_a.clone()))]),
            },
        )
        .unwrap();
    let disp_a = ControlledDispatcher::new_scripted([DispatchResult::Failed(
        OutboxFailureKind::Terminal {
            reason: "422 invalid".into(),
        },
    )]);
    let waker = Waker::from(CountingWaker::new());
    let mut cx = Context::from_waker(&waker);
    let mut flusher_a = std::pin::pin!(run_outbox_flusher(
        store_retain.clone(),
        disp_a,
        sleep_ctrl.handle(),
        OutboxFlushConfig::default()
            .with_terminal_failure_policy(TerminalFailurePolicy::RetainForUser),
        None,
    ));
    assert!(flusher_a.as_mut().poll(&mut cx).is_pending());
    assert_eq!(store_retain.outbox_summary().terminal_failed, 1);
    assert_eq!(store_retain.outbox_summary().total, 2);
    assert_eq!(
        store_retain.record_error("projects", "tmp:a1").as_deref(),
        Some("422 invalid")
    );
    assert!(store_retain.effective_row("projects", &tmp_a).is_some());
    // Discarding terminal failed cascades to `t_dep` and removes both overlays!
    let dropped = store_retain.discard_terminal_failed();
    assert_eq!(dropped.len(), 2);
    assert!(store_retain.outbox_summary().is_idle());
    assert!(store_retain.effective_row("projects", &tmp_a).is_none());
    assert!(store_retain.effective_row("tasks", &EntityId::new("t_dep")).is_none());

    // Case B: AutoRollback immediately discards failed mutation AND cascades to `tmp:` dependents!
    let store_auto = EntityStore::with_clock(clock);
    let tmp_b = EntityId::temp("b1");
    let _ = store_auto
        .enqueue_outbox(
            "projects",
            tmp_b.clone(),
            MutationKind::Insert {
                fields: fields(&[("name", EntityValue::Text("Draft B".into()))]),
            },
        )
        .unwrap();
    let _ = store_auto
        .enqueue_outbox(
            "tasks",
            "t_dep_b",
            MutationKind::Insert {
                fields: fields(&[("project_id", EntityValue::Ref(tmp_b.clone()))]),
            },
        )
        .unwrap();
    let disp_b = ControlledDispatcher::new_scripted([DispatchResult::Failed(
        OutboxFailureKind::Terminal {
            reason: "403 forbidden".into(),
        },
    )]);
    let mut flusher_b = std::pin::pin!(run_outbox_flusher(
        store_auto.clone(),
        disp_b,
        sleep_ctrl.handle(),
        OutboxFlushConfig::default()
            .with_terminal_failure_policy(TerminalFailurePolicy::AutoRollback),
        None,
    ));
    assert!(flusher_b.as_mut().poll(&mut cx).is_pending());
    assert!(store_auto.outbox_summary().is_idle());
    assert!(store_auto.effective_row("projects", &tmp_b).is_none());
    assert!(store_auto.effective_row("tasks", &EntityId::new("t_dep_b")).is_none());
}

#[test]
fn flusher_clear_epoch_race_guard_unauthorized_propagation_and_cancellation_safety() {
    let clock = Shared::new(ManualClock::new(1_000));
    let store = EntityStore::with_outbox(clock.clone(), MutationQueue::new().with_max_attempts(3));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let sleep_ctrl = MockSleepController::default();
    let dispatcher = ControlledDispatcher::new_manual();

    let unauth_events = Arc::new(Mutex::new(Vec::<UnauthorizedEvent>::new()));
    let ue_cb = Arc::clone(&unauth_events);
    let _tok = client.set_unauthorized_callback(Shared::new(move |ev| {
        ue_cb.lock().unwrap().push(ev);
    }));

    let client_for_outbox = client.clone();
    let outbox_unauth_cb = Shared::new(move |ev: UnauthorizedEvent| {
        let _ = client_for_outbox.notify_unauthorized(ev.source, ev.clear_epoch);
    });

    // 1. Concurrency bound (`max_concurrent_records = 2`) + cancellation safety!
    for i in 1..=3 {
        let _ = store
            .enqueue_outbox(
                "tasks",
                format!("r{i}"),
                MutationKind::Insert {
                    fields: fields(&[("v", EntityValue::Int(i))]),
                },
            )
            .unwrap();
    }
    let waker_state = CountingWaker::new();
    let waker = Waker::from(Arc::clone(&waker_state));
    let mut cx = Context::from_waker(&waker);
    {
        let mut flusher = std::pin::pin!(run_outbox_flusher(
            store.clone(),
            dispatcher.clone(),
            sleep_ctrl.handle(),
            OutboxFlushConfig::default().with_max_concurrent_records(2),
            Some(outbox_unauth_cb.clone()),
        ));
        assert!(flusher.as_mut().poll(&mut cx).is_pending());
        assert_eq!(dispatcher.pending_len(), 2, "must cap concurrency to 2 records");
        assert_eq!(store.outbox_summary().in_flight, 2);
        assert_eq!(store.outbox_summary().pending, 1);
        // Drop flusher mid-flight -> cancellation guard MUST revert both InFlight -> Pending!
    }
    assert_eq!(store.outbox_summary().in_flight, 0);
    assert_eq!(store.outbox_summary().pending, 3);
    // Drain dropped dispatcher entries from previous run.
    while dispatcher.pop_pending().is_some() {}

    // 2. Clear-epoch race guard: `store.clear()` while dispatch is in flight drops late result!
    let mut flusher = std::pin::pin!(run_outbox_flusher(
        store.clone(),
        dispatcher.clone(),
        sleep_ctrl.handle(),
        OutboxFlushConfig::default().with_max_concurrent_records(1),
        Some(outbox_unauth_cb),
    ));
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    let in_flight_old = dispatcher.pop_pending().expect("in-flight old");
    assert_eq!(in_flight_old.mutation.record_id, EntityId::new("r1"));

    // Sign out: clear both QueryClient and EntityStore!
    client.clear();
    store.clear();
    assert_eq!(store.clear_epoch(), 1);
    // Old session dispatch completes with Unauthorized -> MUST be dropped silently!
    in_flight_old.resolve(DispatchResult::Unauthorized);
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert!(unauth_events.lock().unwrap().is_empty());
    assert!(store.outbox_summary().is_idle());

    // 3. New session (epoch 1): 401 pauses mutation (no infinite spin!) and notifies once;
    //    `retry_all_failed()` re-dispatches and commits!
    let _m_new = store
        .enqueue_outbox(
            "tasks",
            "new_r1",
            MutationKind::Patch {
                patch: patch(&[("done", FieldOp::Set(EntityValue::Bool(true)))]),
            },
        )
        .unwrap();
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    let d1 = dispatcher.pop_pending().expect("epoch 1 dispatch");
    d1.resolve(DispatchResult::Unauthorized);
    assert!(flusher.as_mut().poll(&mut cx).is_pending());

    assert_eq!(unauth_events.lock().unwrap().len(), 1);
    assert_eq!(unauth_events.lock().unwrap()[0].source, UnauthorizedSource::Outbox);
    assert_eq!(unauth_events.lock().unwrap()[0].clear_epoch, 1);
    assert_eq!(dispatcher.pending_len(), 0, "401 must pause instead of spin-looping");
    assert_eq!(store.failed_mutations().len(), 1);
    assert_eq!(store.failed_mutations()[0].status, MutationStatus::Failed);

    // After token refresh, `retry_all_failed()` wakes flusher and commits cleanly!
    assert_eq!(store.retry_all_failed(), 1);
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    let d2 = dispatcher.pop_pending().expect("retried dispatch");
    d2.resolve(DispatchResult::Committed(CommitOutcome {
        server_id: None,
        server_row: None,
        stamp: Some(SnapshotStamp::new(9, 2_000)),
    }));
    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert!(store.outbox_summary().is_idle());
}

#[test]
fn flusher_accepts_unsized_dyn_dispatcher_and_sets_outbox_dirty_and_ui_wakes() {
    let clock = Shared::new(ManualClock::new(1_000));
    let store = EntityStore::with_clock(clock);
    let sleep_ctrl = MockSleepController::default();

    let ui_wakes = Arc::new(AtomicUsize::new(0));
    let uw = Arc::clone(&ui_wakes);
    let _tok = store.set_wake_callback(Shared::new(move || {
        uw.fetch_add(1, Ordering::Relaxed);
    }));

    // Toggling `set_offline` marks `outbox_dirty` and invokes UI `wake_cb`!
    let mut dirty = nativeview_query::EntityDirtyBatch::new();
    store.set_offline(true);
    assert_eq!(ui_wakes.load(Ordering::Relaxed), 1);
    store.drain_dirty(&mut dirty);
    assert!(dirty.outbox_dirty);

    let _ = store
        .enqueue_outbox(
            "tasks",
            "t1",
            MutationKind::Insert {
                fields: fields(&[("v", EntityValue::Int(1))]),
            },
        )
        .unwrap();
    store.drain_dirty(&mut dirty);
    assert!(dirty.outbox_dirty);

    let dyn_dispatcher: Shared<dyn OutboxDispatcher> =
        ControlledDispatcher::new_scripted([DispatchResult::Committed(CommitOutcome {
            server_id: None,
            server_row: None,
            stamp: Some(SnapshotStamp::new(1, 1_100)),
        })]);

    let waker = Waker::from(CountingWaker::new());
    let mut cx = Context::from_waker(&waker);
    let mut flusher = std::pin::pin!(run_outbox_flusher(
        store.clone(),
        dyn_dispatcher,
        sleep_ctrl.handle(),
        OutboxFlushConfig::default(),
        None,
    ));

    store.set_offline(false);
    store.drain_dirty(&mut dirty);
    assert!(dirty.outbox_dirty);

    assert!(flusher.as_mut().poll(&mut cx).is_pending());
    assert!(store.outbox_summary().is_idle());
    store.drain_dirty(&mut dirty);
    assert!(dirty.outbox_dirty);
}
