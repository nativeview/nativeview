//! Wave 2 adversarial hardening regression tests for `nativeview-query-view`:
//! - `#1`: `<ActionForm>` mid-submit leaf/modal unmount completes `Ok` & `Err` without panicking
//! - `#2`: Stale queued `401 Unauthorized` events dropped across `reset_session()` / `client.clear()`
//!   and never double-reset
//! - `#8`: `UseAction` settles data/error and `is_pending()` atomically in ONE notification under
//!   `FlushMode::Auto`, and stale-session guard drop skips spurious signal writes
//! - `#10`: `QueryBridge::reset_session()` is an inert no-op after provider unmount

use core::cell::RefCell;
use core::future::poll_fn;
use core::task::{Poll, Waker};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_query::{
    ActionKey, Entity, EntityId, EntityOptimisticTx, EntityStore, ManualClock, OptimisticAction,
    OptimisticTx, QueryClientConfig, QueryOptions, Shared, UnauthorizedEvent, UnauthorizedSource,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{create_effect, FlushMode, Signal};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, Procedure,
    RawCall, RawReply, ReplyKind, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, Show, Text};
use nativeview_web_html::HtmlFormEventBufExt;

use crate::common::{pump_settled, ControlledTransport, CreateItem, GetItem, Item};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct HardeningRecord {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
}

impl Entity for HardeningRecord {
    const TABLE: &'static str = "hardening_records";
    fn entity_id(&self) -> EntityId {
        EntityId::new(format!("rec-{}", self.id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct SaveRecordArgs {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    fail: bool,
}

impl FormDecode for SaveRecordArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let id = pairs.get("id").and_then(|s| s.parse::<u64>().ok()).unwrap_or(1);
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "Title is required");
        }
        let fail = pairs.get("fail").is_some_and(|v| v == "true");
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Self { id, title, fail })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum HardeningErr {
    #[n(0)]
    Validation(#[n(0)] FieldErrors),
}

impl DomainStatus for HardeningErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::InvalidArgument
    }
    fn field_errors(&self) -> Option<&FieldErrors> {
        match self {
            Self::Validation(fe) => Some(fe),
        }
    }
}

procedures! {
    query GetHardeningRecord = "hardening.v1.Records/Get" (u64) -> HardeningRecord, HardeningErr,
        tags |id, sink| { sink.push(Tag64::keyed("hrec", *id)); };
    action SaveHardeningRecord = "hardening.v1.Records/Save" (SaveRecordArgs) -> HardeningRecord, HardeningErr,
        invalidates |args, sink| { sink.push(Tag64::keyed("hrec", args.id)); };
}

impl OptimisticAction<CborCodec> for SaveHardeningRecord {
    fn action_key(args: &Self::Args) -> ActionKey {
        ActionKey::record(HardeningRecord::TABLE, &format!("rec-{}", args.id))
    }
    fn apply_optimistic(args: &Self::Args, tx: &mut OptimisticTx<'_, CborCodec>) {
        let title = args.title.clone();
        let _ = tx.update_query::<GetHardeningRecord>(&args.id, move |prev| HardeningRecord {
            id: prev.id,
            title: title.clone(),
        });
    }
    fn apply_entity_optimistic(args: &Self::Args, tx: &mut EntityOptimisticTx<'_>) {
        let title = args.title.clone();
        tx.patch::<HardeningRecord>(format!("rec-{}", args.id), move |r| {
            r.title = title.clone();
        });
    }
    fn on_settled(_args: &Self::Args, output: &Self::Output, entities: &EntityStore) {
        entities.upsert(HardeningRecord {
            id: output.id,
            title: format!("{} (settled)", output.title),
        });
    }
}

struct Gate {
    done: Mutex<bool>,
    waker: Mutex<Option<Waker>>,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            done: Mutex::new(false),
            waker: Mutex::new(None),
        })
    }
    fn open(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            w.wake();
        }
    }
    async fn wait(self: Arc<Self>) {
        poll_fn(|cx| {
            if *self.done.lock().unwrap_or_else(|e| e.into_inner()) {
                return Poll::Ready(());
            }
            *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

#[derive(Clone, Default)]
struct GatedRecordTransport {
    gates: Arc<Mutex<VecDeque<Arc<Gate>>>>,
}

impl GatedRecordTransport {
    fn arm_gate(&self) -> Arc<Gate> {
        let g = Gate::new();
        self.gates.lock().unwrap_or_else(|e| e.into_inner()).push_back(Arc::clone(&g));
        g
    }
}

impl Transport for GatedRecordTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let gates = Arc::clone(&self.gates);
        Box::pin(async move {
            let codec = CborCodec::default();
            if req.name != SaveHardeningRecord::NAME {
                return Err(TransportError::new("unexpected procedure"));
            }
            let gate = gates.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            if let Some(g) = gate {
                g.wait().await;
            }
            let args: SaveRecordArgs = codec
                .decode_bounded(&req.body)
                .map_err(|e| TransportError::new(e.to_string()))?;
            let mut body = Vec::new();
            if args.fail {
                let mut fe = FieldErrors::new();
                fe.push("title", "Rejected by server");
                codec
                    .encode_into(&HardeningErr::Validation(fe), &mut body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 422,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            codec
                .encode_into(&HardeningRecord { id: args.id, title: args.title }, &mut body)
                .map_err(|e| TransportError::new(e.to_string()))?;
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: vec![Tag64::keyed("hrec", args.id)],
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

#[test]
fn action_form_mid_submit_modal_unmount_completes_ok_and_err_without_panic() {
    // 1. Default-optimistic `<ActionForm>` inside a `<Show>` modal unmounted mid-submit for BOTH
    //    `Ok` (verifying `on_settled` still commits) and `Err` (verifying rollback without panic).
    let transport = GatedRecordTransport::default();
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    entities.upsert(HardeningRecord { id: 1, title: "Initial".into() });

    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let show_cap = Rc::clone(&show_slot);
    let entities_mount = entities.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let show = Signal::new(true);
            *show_cap.borrow_mut() = Some(show);
            // Internal `use_action_form` lives inside `<Show>`, so hiding `<Show>` disposes
            // `StoredValue<QueryBridge>` and `ActionFormState` while provider stays mounted.
            Show::new(show, move || {
                ActionForm::<SaveHardeningRecord>::new("/records/save")
                    .test_id("modal-opt-form")
                    .with_default_optimism()
                    .child(Text("modal"))
            })
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let show = show_slot.borrow().expect("show");

    // Ok path: submit -> optimistic applied -> unmount modal -> RPC completes -> 0 panic, settled!
    let ok_gate = transport.arm_gate();
    let form_node = surface.store().get_by_test_id("modal-opt-form").expect("form");
    let mut batch_ok = EventBatchBuf::new();
    batch_ok.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "id=1&title=ModalSaved");
    assert!(surface.dispatch_events(batch_ok.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(entities.get::<HardeningRecord>("rec-1").unwrap().title, "ModalSaved");
    assert!(entities.record_status::<HardeningRecord>("rec-1").is_optimistic);

    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    ok_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(entities.get::<HardeningRecord>("rec-1").unwrap().title, "ModalSaved (settled)");
    assert!(!entities.record_status::<HardeningRecord>("rec-1").is_optimistic);

    // Err path: remount -> submit failing RPC -> unmount modal -> RPC returns Err -> 0 panic!
    surface.run_in_runtime(|| show.set(true));
    pump_settled(&mut surface, &mut frame);
    let err_gate = transport.arm_gate();
    let form_node2 = surface.store().get_by_test_id("modal-opt-form").expect("form 2");
    let mut batch_err = EventBatchBuf::new();
    batch_err.push_form_submit(
        SurfaceId::ROOT,
        form_node2,
        TimestampUs(2),
        "id=1&title=ModalFail&fail=true",
    );
    assert!(surface.dispatch_events(batch_err.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(entities.get::<HardeningRecord>("rec-1").unwrap().title, "ModalFail");

    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    err_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        entities.get::<HardeningRecord>("rec-1").unwrap().title,
        "ModalSaved (settled)",
        "mid-submit unmount + Err must roll back optimistic entity without panicking"
    );
    assert!(!entities.record_status::<HardeningRecord>("rec-1").is_optimistic);

    // 2. Standard (non-optimistic) `<ActionForm>` mid-submit unmount completes Ok & Err cleanly.
    let std_transport = ControlledTransport::new(true);
    let std_client = erased_query_client_with_clock(
        std_transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let std_show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let std_show_cap = Rc::clone(&std_show_slot);
    let mut std_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(std_client, move || {
            let show = Signal::new(true);
            *std_show_cap.borrow_mut() = Some(show);
            Show::new(show, move || {
                ActionForm::<CreateItem>::new("/items/create")
                    .test_id("modal-std-form")
                    .child(Text("std"))
            })
        })
    });
    let mut std_frame = 0u64;
    pump_settled(&mut std_surface, &mut std_frame);
    let std_show = std_show_slot.borrow().expect("std_show");

    for (ts, payload, reject) in [(3, "title=OkItem", None), (4, "title=DupItem", Some("DupItem"))] {
        std_transport.state.lock().expect("lock").defer = true;
        std_transport.state.lock().expect("lock").reject_title = reject.map(str::to_owned);
        std_surface.run_in_runtime(|| std_show.set(true));
        pump_settled(&mut std_surface, &mut std_frame);
        let node = std_surface.store().get_by_test_id("modal-std-form").expect("std form");
        let mut batch = EventBatchBuf::new();
        batch.push_form_submit(SurfaceId::ROOT, node, TimestampUs(ts), payload);
        assert!(std_surface.dispatch_events(batch.as_validated()));
        pump_settled(&mut std_surface, &mut std_frame);
        std_surface.run_in_runtime(|| std_show.set(false));
        pump_settled(&mut std_surface, &mut std_frame);
        std_transport.release();
        pump_settled(&mut std_surface, &mut std_frame);
    }
    assert_eq!(std_transport.call_count(), 2);
}

#[test]
fn stale_queued_401_dropped_across_reset_session_and_client_clear_without_double_reset() {
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let seen_unauth: Rc<RefCell<Vec<UnauthorizedEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let (br_cap, seen_cap) = (Rc::clone(&bridge_slot), Rc::clone(&seen_unauth));
    let (client_mount, entities_mount) = (client.clone(), entities.clone());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            *br_cap.borrow_mut() = Some(use_query_bridge());
            Text("unauth-guard")
        })
        .entity_store(entities_mount)
        .auto_reset_on_unauthorized(true)
        .on_unauthorized(move |ev| seen_cap.borrow_mut().push(ev))
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_slot.borrow().clone().expect("bridge");

    // 1. Queue 401 for epoch 0 -> `reset_session()` (epoch 1) -> seed Session B -> flush:
    //    epoch-0 401 must NOT fire or wipe Session B.
    let epoch0 = client.clear_epoch();
    assert!(client.notify_unauthorized(UnauthorizedSource::Realtime, epoch0));
    surface.run_in_runtime(|| bridge.reset_session());
    let epoch1 = client.clear_epoch();
    assert_eq!(epoch1, epoch0 + 1);

    let h = client
        .subscribe::<GetItem>(&1u64, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client
        .set_query_data::<GetItem>(&1u64, Item { id: 1, name: "SessionB Query".into() })
        .unwrap();
    entities.upsert(HardeningRecord { id: 1, title: "SessionB Entity".into() });

    surface.run_in_runtime(|| { let _ = bridge.flush_dirty_slots(); });
    assert!(seen_unauth.borrow().is_empty(), "stale epoch-0 401 must not fire after reset_session");
    assert_eq!(client.clear_epoch(), epoch1);
    assert_eq!(client.read::<GetItem>(h).data.unwrap().name, "SessionB Query");
    assert_eq!(entities.get::<HardeningRecord>("rec-1").unwrap().title, "SessionB Entity");

    // 2. Queue 401 for epoch 1 -> direct `client.clear()` (epoch 2) -> seed Session C -> flush:
    //    epoch-1 401 must be skipped cleanly!
    assert!(client.notify_unauthorized(UnauthorizedSource::Outbox, epoch1));
    client.clear();
    let epoch2 = client.clear_epoch();
    assert_eq!(epoch2, epoch1 + 1);
    client
        .set_query_data::<GetItem>(&1u64, Item { id: 1, name: "SessionC Query".into() })
        .unwrap();
    surface.run_in_runtime(|| { let _ = bridge.flush_dirty_slots(); });
    assert!(seen_unauth.borrow().is_empty(), "stale epoch-1 401 must not fire after client.clear");
    assert_eq!(client.clear_epoch(), epoch2);
    assert_eq!(client.read::<GetItem>(h).data.unwrap().name, "SessionC Query");

    // 3. Two queued 401s (epoch 2 + epoch 3) drained together never double-reset: epoch 2 skipped,
    //    epoch 3 resets exactly once (3 -> 4).
    assert!(client.notify_unauthorized(UnauthorizedSource::Realtime, epoch2));
    client.clear();
    let epoch3 = client.clear_epoch();
    assert!(client.notify_unauthorized(UnauthorizedSource::Outbox, epoch3));

    surface.run_in_runtime(|| { let _ = bridge.flush_dirty_slots(); });
    assert_eq!(seen_unauth.borrow().len(), 1);
    assert_eq!(seen_unauth.borrow()[0].clear_epoch, epoch3);
    assert_eq!(client.clear_epoch(), epoch3 + 1, "two queued 401s must reset at most once");
    client.unsubscribe(h);
}

#[test]
fn use_action_settles_pending_and_outcome_atomically_under_auto_flush() {
    let transport = GatedRecordTransport::default();
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    type Observation = (bool, Option<String>, bool);
    let log: Rc<RefCell<Vec<Observation>>> = Rc::new(RefCell::new(Vec::new()));
    let act_slot: Rc<RefCell<Option<UseAction<SaveHardeningRecord>>>> = Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let (log_cap, act_cap, br_cap) = (
        Rc::clone(&log),
        Rc::clone(&act_slot),
        Rc::clone(&bridge_slot),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let act = use_action::<SaveHardeningRecord>();
            *act_cap.borrow_mut() = Some(act);
            *br_cap.borrow_mut() = Some(use_query_bridge());
            let log_inner = Rc::clone(&log_cap);
            create_effect(move || {
                log_inner.borrow_mut().push((
                    act.is_pending(),
                    act.data().map(|d| d.title.clone()),
                    act.error().is_some(),
                ));
            });
            Text("atomic-action")
        })
    });

    surface.runtime().set_flush_mode(FlushMode::Auto);
    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = act_slot.borrow().expect("act");
    let bridge = bridge_slot.borrow().clone().expect("bridge");

    assert_eq!(log.borrow().as_slice(), &[(false, None, false)]);

    // 1. Ok path: `(true, None, false)` -> `(false, Some("AtomicOk"), false)` in ONE transition!
    let ok_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(SaveRecordArgs { id: 1, title: "AtomicOk".into(), fail: false });
    });
    assert_eq!(log.borrow().as_slice(), &[(false, None, false), (true, None, false)]);

    ok_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        log.borrow().as_slice(),
        &[
            (false, None, false),
            (true, None, false),
            (false, Some("AtomicOk".into()), false),
        ],
        "action settlement must never emit transient (is_pending=true, data=Some(_))"
    );

    // 2. Err path: `(true, Some, false)` -> `(false, Some, true)` in ONE transition!
    log.borrow_mut().clear();
    let err_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(SaveRecordArgs { id: 1, title: "AtomicErr".into(), fail: true });
    });
    assert_eq!(log.borrow().as_slice(), &[(true, Some("AtomicOk".into()), false)]);

    err_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        log.borrow().as_slice(),
        &[
            (true, Some("AtomicOk".into()), false),
            (false, Some("AtomicOk".into()), true),
        ],
        "action error settlement must never emit transient (is_pending=true, error=Some(_))"
    );

    // 3. Stale-session action finishing after new session already synced `clear_epoch` must NOT
    //    cause a spurious signal write in the new session!
    let old_session_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(SaveRecordArgs { id: 1, title: "OldSession".into(), fail: false });
    });
    surface.run_in_runtime(|| bridge.reset_session());
    pump_settled(&mut surface, &mut frame);

    let new_session_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(SaveRecordArgs { id: 1, title: "NewSession".into(), fail: false });
    });
    let len_before_stale = log.borrow().len();

    old_session_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        log.borrow().len(),
        len_before_stale,
        "stale pre-reset action finishing in a synced new session must not trigger a signal write"
    );

    new_session_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(log.borrow().last(), Some(&(false, Some("NewSession".into()), false)));
}

#[test]
fn reset_session_after_provider_unmount_is_inert_noop() {
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let (show_cap, br_cap) = (Rc::clone(&show_slot), Rc::clone(&bridge_slot));
    let (client_mount, entities_mount) = (client.clone(), entities.clone());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *show_cap.borrow_mut() = Some(show);
        Show::new(show, move || {
            let br_inner = Rc::clone(&br_cap);
            QueryClientProvider::new(client_mount.clone(), move || {
                *br_inner.borrow_mut() = Some(use_query_bridge());
                Text("mounted-provider")
            })
            .entity_store(entities_mount.clone())
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_slot.borrow().clone().expect("bridge");

    surface.run_in_runtime(|| show_slot.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);

    let client_epoch_before = client.clear_epoch();
    let entity_epoch_before = entities.clear_epoch();

    surface.run_in_runtime(|| bridge.reset_session());

    assert_eq!(
        client.clear_epoch(),
        client_epoch_before,
        "reset_session() after provider unmount must not advance client.clear_epoch()"
    );
    assert_eq!(
        entities.clear_epoch(),
        entity_epoch_before,
        "reset_session() after provider unmount must not advance entity_store.clear_epoch()"
    );
}
