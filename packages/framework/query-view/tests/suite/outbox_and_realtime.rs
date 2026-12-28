//! Integration tests for `use_outbox` + `QueryClientProvider::outbox_dispatcher` and
//! `use_realtime` + `QueryClientProvider::realtime` + dynamic `attach_realtime`/`detach_realtime`,
//! coalesced tag flush via `SleepHandle`, `RealtimeRowPatch` racing with active optimistic
//! overlays, `RealtimeDirective::Batch`, `Resync` & reconnect catch-up, and 401 -> `reset_session`.

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::{Context, Poll, Waker};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::SurfaceId;
use nativeview_query::{
    default_tag_decoder, CommitOutcome, DispatchResult, DispatchToken, Entity, EntityId,
    EntityRecord, EntityStore, EntityValue, FieldMap, FieldOp, FieldPatch, ManualClock,
    MemoryRealtimeSource, OutboxDispatcher, OutboxFailureKind, OutboxFlushConfig,
    QueryClientConfig, QueryOptions, QueuedMutation, RealtimeBridgeConfig,
    RealtimeConnectionState, RealtimeDirective, RealtimeError, RealtimeRawEvent, RealtimeRowPatch,
    Shared, SleepHandle, SnapshotStamp, TerminalFailurePolicy, UnauthorizedEvent,
    UnauthorizedSource,
};
use nativeview_query_view::prelude::*;
use nativeview_rpc::{BoxFuture, Tag64};
use nativeview_test_support::text::live_texts;
use nativeview_view::{ReactiveSurface, Text};

use crate::common::{pump_settled, ControlledTransport, GetItem};

#[derive(Default)]
struct SleepEntry {
    delay_ms: u32,
    done: bool,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
struct ManualSleep {
    entries: Arc<Mutex<Vec<Arc<Mutex<SleepEntry>>>>>,
}

impl ManualSleep {
    fn handle(&self) -> SleepHandle {
        let entries = Arc::clone(&self.entries);
        SleepHandle::new(move |ms| {
            let entry = Arc::new(Mutex::new(SleepEntry {
                delay_ms: ms,
                done: false,
                waker: None,
            }));
            entries.lock().expect("lock").push(Arc::clone(&entry));
            Box::pin(ManualSleepFut { entry })
        })
    }

    fn delays(&self) -> Vec<u32> {
        self.entries
            .lock()
            .expect("lock")
            .iter()
            .map(|e| e.lock().expect("lock").delay_ms)
            .collect()
    }

    fn complete_next(&self) -> bool {
        let next = self
            .entries
            .lock()
            .expect("lock")
            .iter()
            .find(|e| !e.lock().expect("lock").done)
            .cloned();
        let Some(entry) = next else {
            return false;
        };
        let w = {
            let mut g = entry.lock().expect("lock");
            g.done = true;
            g.waker.take()
        };
        if let Some(w) = w {
            w.wake();
        }
        true
    }
}

struct ManualSleepFut {
    entry: Arc<Mutex<SleepEntry>>,
}

impl Future for ManualSleepFut {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut g = self.entry.lock().expect("lock");
        if g.done {
            Poll::Ready(())
        } else {
            g.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BoardTask {
    id: String,
    title: String,
}

impl Entity for BoardTask {
    const TABLE: &'static str = "board_tasks";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

impl EntityRecord for BoardTask {
    fn to_fields(&self) -> FieldMap {
        let mut m = BTreeMap::new();
        m.insert("title".to_owned(), EntityValue::Text(self.title.clone()));
        m
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        Some(Self {
            id: id.as_str().to_owned(),
            title: fields.get("title")?.as_str()?.to_owned(),
        })
    }
}

struct ScriptedDispatcher {
    results: Mutex<VecDeque<DispatchResult>>,
    dispatches: AtomicUsize,
}

impl ScriptedDispatcher {
    fn shared(results: impl IntoIterator<Item = DispatchResult>) -> Shared<dyn OutboxDispatcher> {
        Shared::new(Self {
            results: Mutex::new(results.into_iter().collect()),
            dispatches: AtomicUsize::new(0),
        })
    }

    fn with_counter(
        results: impl IntoIterator<Item = DispatchResult>,
    ) -> (Arc<Self>, Shared<dyn OutboxDispatcher>) {
        let arc = Arc::new(Self {
            results: Mutex::new(results.into_iter().collect()),
            dispatches: AtomicUsize::new(0),
        });
        let dyn_disp: Shared<dyn OutboxDispatcher> = arc.clone();
        (arc, dyn_disp)
    }
}

impl OutboxDispatcher for ScriptedDispatcher {
    fn dispatch<'a>(
        &'a self,
        _mutation: QueuedMutation,
        _token: DispatchToken,
    ) -> BoxFuture<'a, DispatchResult> {
        self.dispatches.fetch_add(1, Ordering::Relaxed);
        let res = self
            .results
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or(DispatchResult::Committed(CommitOutcome {
                server_id: None,
                server_row: None,
                stamp: None,
            }));
        Box::pin(async move { res })
    }
}

#[test]
fn use_outbox_offline_auto_flush_retain_vs_auto_rollback_undo_redo_and_401() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        clock,
        QueryClientConfig::default(),
    );
    let sleep = ManualSleep::default();

    // Script:
    // 1. First mutation commits with server ID "srv-1".
    // 2. Second mutation fails terminally -> retained for user (`RetainForUser`).
    // 3. Third mutation returns 401 Unauthorized -> triggers provider `on_unauthorized` + auto reset!
    let (disp_raw, disp) = ScriptedDispatcher::with_counter([
        DispatchResult::Committed(CommitOutcome {
            server_id: Some(EntityId::new("srv-1")),
            server_row: None,
            stamp: Some(SnapshotStamp::new(1, 1_100)),
        }),
        DispatchResult::Failed(OutboxFailureKind::Terminal {
            reason: "422 invalid".into(),
        }),
        DispatchResult::Unauthorized,
    ]);

    let unauth_seen: Rc<RefCell<Vec<UnauthorizedEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let unauth_cap = Rc::clone(&unauth_seen);
    let outbox_slot: Rc<RefCell<Option<UseOutbox>>> = Rc::new(RefCell::new(None));
    let outbox_cap = Rc::clone(&outbox_slot);
    let store_slot: Rc<RefCell<Option<EntityStore>>> = Rc::new(RefCell::new(None));
    let store_cap = Rc::clone(&store_slot);

    let sleep_handle = sleep.handle();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let ob = use_outbox();
            *outbox_cap.borrow_mut() = Some(ob);
            *store_cap.borrow_mut() = Some(use_entity_store());
            Text(move || {
                let s = ob.summary();
                format!(
                    "off={}:tot={}:err={}:u={}:r={}",
                    ob.is_offline(),
                    s.total,
                    ob.has_errors(),
                    ob.can_undo(),
                    ob.can_redo()
                )
            })
        })
        .sleep(sleep_handle)
        .outbox_dispatcher(
            disp,
            OutboxFlushConfig::default()
                .with_max_concurrent_records(1)
                .with_terminal_failure_policy(TerminalFailurePolicy::RetainForUser),
        )
        .auto_reset_on_unauthorized(true)
        .on_unauthorized(move |ev| {
            unauth_cap.borrow_mut().push(ev);
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ob = outbox_slot.borrow().expect("outbox");
    let store = store_slot.borrow().clone().expect("store");

    // 1. Go offline -> reactive UI updates instantaneously without polling!
    surface.run_in_runtime(|| ob.set_offline(true));
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("off=true:tot=0:err=false:u=false:r=false"));
    assert!(sleep.delays().is_empty(), "idle offline must arm 0 timers");

    // 2. Enqueue record insert offline + test undo/redo!
    surface.run_in_runtime(|| {
        let _ = ob
            .enqueue_record_insert(&BoardTask {
                id: "tmp:b1".into(),
                title: "First".into(),
            })
            .unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("off=true:tot=1:err=false:u=true:r=false"));
    assert_eq!(disp_raw.dispatches.load(Ordering::Relaxed), 0);

    // Undo then redo while offline.
    surface.run_in_runtime(|| {
        let _ = ob.undo().unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("u=false:r=true"));

    surface.run_in_runtime(|| {
        let _ = ob.redo().unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("u=true:r=false"));

    // Clear and enqueue a single clean record insert, then go online -> auto-flushes with 0 polling!
    store.clear();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        ob.set_offline(true);
        let _ = ob
            .enqueue_record_insert(&BoardTask {
                id: "tmp:clean1".into(),
                title: "Ship".into(),
            })
            .unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(disp_raw.dispatches.load(Ordering::Relaxed), 0);

    surface.run_in_runtime(|| ob.set_offline(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(disp_raw.dispatches.load(Ordering::Relaxed), 1);
    assert_eq!(store.resolve_id(&EntityId::temp("clean1")), EntityId::new("srv-1"));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("off=false:tot=0:err=false"));

    // 3. Terminal failure (`RetainForUser`) surfaces in `has_errors()` / `failed_mutations()`,
    //    then `discard_all_terminal_failed()` clears it!
    surface.run_in_runtime(|| {
        let _ = ob
            .enqueue_record_insert(&BoardTask {
                id: "tmp:bad".into(),
                title: "Bad".into(),
            })
            .unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("off=false:tot=1:err=true"));
    assert_eq!(surface.run_in_runtime(|| ob.failed_mutations().len()), 1);
    surface.run_in_runtime(|| {
        let _ = ob.discard_all_terminal_failed();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("off=false:tot=0:err=false"));

    // 4. 401 Unauthorized from outbox flusher triggers `auto_reset_on_unauthorized` + user callback!
    let epoch_before = store.clear_epoch();
    surface.run_in_runtime(|| {
        let _ = ob
            .enqueue_record_insert(&BoardTask {
                id: "tmp:unauth".into(),
                title: "Expired Session".into(),
            })
            .unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(unauth_seen.borrow().len(), 1);
    assert_eq!(unauth_seen.borrow()[0].source, UnauthorizedSource::Outbox);
    assert!(
        store.clear_epoch() > epoch_before,
        "auto_reset_on_unauthorized must reset session before callback"
    );
    assert!(store.outbox_summary().is_idle());
}

#[test]
fn use_outbox_auto_rollback_policy_reverts_terminal_failure_automatically() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        clock,
        QueryClientConfig::default(),
    );
    let disp = ScriptedDispatcher::shared([DispatchResult::Failed(OutboxFailureKind::Terminal {
        reason: "403".into(),
    })]);
    let ob_slot: Rc<RefCell<Option<UseOutbox>>> = Rc::new(RefCell::new(None));
    let ob_cap = Rc::clone(&ob_slot);
    let store_slot: Rc<RefCell<Option<EntityStore>>> = Rc::new(RefCell::new(None));
    let store_cap = Rc::clone(&store_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            *ob_cap.borrow_mut() = Some(use_outbox());
            *store_cap.borrow_mut() = Some(use_entity_store());
            Text("auto-rollback")
        })
        .outbox_dispatcher(
            disp,
            OutboxFlushConfig::default()
                .with_terminal_failure_policy(TerminalFailurePolicy::AutoRollback),
        )
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ob = ob_slot.borrow().expect("ob");
    let store = store_slot.borrow().clone().expect("store");

    surface.run_in_runtime(|| {
        let _ = ob
            .enqueue_record_insert(&BoardTask {
                id: "tmp:dropme".into(),
                title: "Will AutoRollback".into(),
            })
            .unwrap();
    });
    pump_settled(&mut surface, &mut frame);
    assert!(store.outbox_summary().is_idle());
    assert!(store
        .effective_row("board_tasks", &EntityId::temp("dropme"))
        .is_none());
}

#[test]
fn use_realtime_coalescing_patch_rebase_resync_dynamic_attach_and_401_reset() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = ControlledTransport::new(false);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let sleep = ManualSleep::default();

    let source1 = Shared::new(MemoryRealtimeSource::new());
    let source1_dyn: Shared<dyn RealtimeSource> = source1.clone();

    let decoder = Shared::new(|raw: &RealtimeRawEvent| {
        if raw.event == "patch_and_inv" {
            let mut fields = BTreeMap::new();
            fields.insert("title".to_owned(), EntityValue::Text("ServerRow".into()));
            fields.insert("owner".to_owned(), EntityValue::Text("ServerOwner".into()));
            return RealtimeDirective::Batch(vec![
                RealtimeDirective::EntityPatch(RealtimeRowPatch::Upsert {
                    table: "board_tasks".into(),
                    id: EntityId::new("r1"),
                    fields,
                    sequence: 10,
                }),
                RealtimeDirective::InvalidateTags(vec![Tag64::keyed("item", 1u64)]),
            ]);
        }
        default_tag_decoder()(raw)
    });

    let rt_slot: Rc<RefCell<Option<UseRealtime>>> = Rc::new(RefCell::new(None));
    let br_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    type ResetCallbackSlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
    let reset_slot: ResetCallbackSlot = Rc::new(RefCell::new(None));
    let unauth_hits = Rc::new(RefCell::new(0usize));
    let unauth_cap = Rc::clone(&unauth_hits);
    let rt_cap = Rc::clone(&rt_slot);
    let br_cap = Rc::clone(&br_slot);
    let reset_cap = Rc::clone(&reset_slot);

    let sleep_handle = sleep.handle();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let q = use_query_of_with(
                GetItem,
                1u64,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let rt = use_realtime();
            let reset_fn = use_session_reset();
            *rt_cap.borrow_mut() = Some(rt);
            *br_cap.borrow_mut() = Some(use_query_bridge());
            *reset_cap.borrow_mut() = Some(Rc::new(reset_fn));
            Text(move || {
                let name = q.data().map_or_else(|| "none".into(), |i| i.name.clone());
                format!(
                    "q={name}|st={:?}|rc={}|ev={}",
                    rt.state(),
                    rt.reconnect_count(),
                    rt.last_event_id().unwrap_or_default()
                )
            })
        })
        .sleep(sleep_handle)
        .realtime(
            source1_dyn,
            decoder,
            RealtimeBridgeConfig::default().with_coalesce_ms(50),
        )
        .auto_reset_on_unauthorized(true)
        .on_unauthorized(move |_ev| {
            *unauth_cap.borrow_mut() += 1;
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let rt_hook = rt_slot.borrow().expect("use_realtime");
    let bridge = br_slot.borrow().clone().expect("bridge");

    assert_eq!(transport.call_count(), 1);
    source1.set_state(RealtimeConnectionState::Connected);
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| rt_hook.is_connected()));

    // 1. Seed an active optimistic field patch on ("board_tasks", "r1") BEFORE realtime upsert arrives!
    let mut fp: FieldPatch = BTreeMap::new();
    fp.insert(
        "title".to_owned(),
        FieldOp::Set(EntityValue::Text("LocalOptimisticTitle".into())),
    );
    let opt_h = bridge
        .entity_store()
        .apply_optimistic(|tx| {
            tx.patch_fields("board_tasks", "r1", fp);
        });

    // Emit ONE `Batch` event applying EntityPatch + buffered InvalidateTags (50ms coalesce window).
    source1.emit_event(RealtimeRawEvent::new(
        "patch_and_inv",
        "",
        Some("evt-1".into()),
    ));
    // Second burst event inside same window -> still only ONE 50ms timer!
    source1.emit_event(RealtimeRawEvent::new(
        "invalidate",
        format!("{:x}", Tag64::keyed("item", 1u64).raw()),
        Some("evt-2".into()),
    ));
    pump_settled(&mut surface, &mut frame);

    // EntityPatch applied immediately AND rebased active optimistic overlay cleanly!
    let row = bridge
        .entity_store()
        .effective_row("board_tasks", &EntityId::new("r1"))
        .expect("effective row");
    assert_eq!(row.fields["owner"], EntityValue::Text("ServerOwner".into()));
    assert_eq!(
        row.fields["title"],
        EntityValue::Text("LocalOptimisticTitle".into()),
        "optimistic overlay must rebase cleanly on top of incoming RealtimeRowPatch"
    );
    bridge.entity_store().rollback_optimistic(&opt_h);

    // Tag invalidation NOT flushed until 50ms coalescing timer fires!
    assert_eq!(transport.call_count(), 1, "burst must wait for coalescing window");
    assert_eq!(sleep.delays(), vec![50], "burst must arm exactly ONE 50ms timer");
    assert!(sleep.complete_next());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        transport.call_count(),
        2,
        "coalescing timer expiry must flush tags and refetch query once"
    );
    assert_eq!(
        surface.run_in_runtime(|| rt_hook.last_event_id().as_deref().map(str::to_owned)),
        Some("evt-2".into())
    );

    // 2. Reconnecting -> Connected triggers catch-up resync + increments reconnect_count!
    source1.set_state(RealtimeConnectionState::Reconnecting {
        attempt: 1,
        delay_ms: 250,
    });
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| rt_hook.is_reconnecting()));

    source1.set_state(RealtimeConnectionState::Connected);
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| rt_hook.reconnect_count()), 1);
    assert_eq!(transport.call_count(), 3, "reconnect catch-up must refetch");

    // 3. Explicit Resync directive also refetches.
    source1.emit_event(RealtimeRawEvent::new("resync", "", None));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 4);

    // 4. Dynamic `attach_realtime` replaces source1 (closing it!) + `detach_realtime` closes source2.
    let source2 = Shared::new(MemoryRealtimeSource::new());
    let source2_dyn: Shared<dyn RealtimeSource> = source2.clone();
    surface.run_in_runtime(|| {
        let _ = bridge.attach_realtime(
            source2_dyn,
            default_tag_decoder(),
            RealtimeBridgeConfig::default().with_coalesce_ms(0),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert!(source1.is_closed());
    source2.set_state(RealtimeConnectionState::Connected);
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| rt_hook.is_connected()));

    // 5. Realtime 401 -> `auto_reset_on_unauthorized` detaches realtime + clears session + invokes cb!
    let prev_epoch = bridge.client().clear_epoch();
    source2.emit_error(RealtimeError::Unauthorized(401));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(*unauth_hits.borrow(), 1);
    assert!(bridge.client().clear_epoch() > prev_epoch);
    assert!(bridge.realtime().is_none());
    assert!(source2.is_closed());
    assert_eq!(
        surface.run_in_runtime(|| rt_hook.state()),
        RealtimeConnectionState::Disconnected
    );

    // 6. `use_session_reset()` resets cleanly again.
    let before_manual = bridge.client().clear_epoch();
    surface.run_in_runtime(|| {
        reset_slot.borrow().as_ref().unwrap()();
    });
    assert_eq!(bridge.client().clear_epoch(), before_manual + 1);
}
