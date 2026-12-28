//! Regression tests guaranteeing consistent optimistic apply and rollback ordering across
//! `QueryClient::execute_optimistic_action_with_entities`, `UseOptimisticAction::run`
//! (`UseAction::run_default`), `UseOptimisticAction::call` (`UseAction::call_default`), and
//! `ActionForm::with_default_optimism`:
//! - Apply order: `apply_entity_optimistic` ALWAYS runs BEFORE `apply_optimistic` (so query
//!   optimistic builders observe the entity store already updated).
//! - Rollback order: symmetrical LIFO (query cache rolls back BEFORE entity store rolls back) on
//!   both RPC error and mid-flight cancellation.

use core::cell::RefCell;
use core::future::poll_fn;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_query::{
    ActionKey, Entity, EntityId, EntityOptimisticTx, EntityStore, ManualClock, OptimisticAction,
    OptimisticTx, QueryClientConfig, QueryOptions, RecordKey, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, Procedure,
    RawCall, RawReply, ReplyKind, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, Text};
use nativeview_web_html::HtmlFormEventBufExt;

use crate::common::pump_settled;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct OrderRecord {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
}

impl Entity for OrderRecord {
    const TABLE: &'static str = "order_records";

    fn entity_id(&self) -> EntityId {
        EntityId::new(format!("ord-{}", self.id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateOrderArgs {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    fail: bool,
}

impl FormDecode for UpdateOrderArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let id = pairs
            .get("id")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);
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
enum OrderErr {
    #[n(0)]
    Rejected,
}

impl DomainStatus for OrderErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::PermissionDenied
    }
}

procedures! {
    query GetOrderRecord = "order_test.v1.Records/Get" (u64) -> OrderRecord, OrderErr,
        tags |id, sink| { sink.push(Tag64::keyed("ord", *id)); };
    action UpdateOrderRecord = "order_test.v1.Records/Update" (UpdateOrderArgs) -> OrderRecord, OrderErr,
        invalidates |args, sink| { sink.push(Tag64::keyed("ord", args.id)); };
}

struct OrderProbe {
    events: Vec<&'static str>,
    entities: EntityStore,
}

thread_local! {
    static ACTIVE_PROBE: RefCell<Option<Arc<Mutex<OrderProbe>>>> = const { RefCell::new(None) };
}

struct ProbeGuard;

impl ProbeGuard {
    fn install(entities: EntityStore) -> (Self, Arc<Mutex<OrderProbe>>) {
        let probe = Arc::new(Mutex::new(OrderProbe {
            events: Vec::new(),
            entities,
        }));
        ACTIVE_PROBE.with(|slot| {
            *slot.borrow_mut() = Some(Arc::clone(&probe));
        });
        (Self, probe)
    }
}

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        ACTIVE_PROBE.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
}

fn with_probe(f: impl FnOnce(&mut OrderProbe)) {
    ACTIVE_PROBE.with(|slot| {
        if let Some(p) = slot.borrow().as_ref() {
            f(&mut p.lock().unwrap_or_else(|e| e.into_inner()));
        }
    });
}

impl OptimisticAction<CborCodec> for UpdateOrderRecord {
    fn action_key(args: &Self::Args) -> ActionKey {
        ActionKey::record(OrderRecord::TABLE, &format!("ord-{}", args.id))
    }

    fn apply_entity_optimistic(args: &Self::Args, tx: &mut EntityOptimisticTx<'_>) {
        with_probe(|p| p.events.push("apply_entity"));
        let title = args.title.clone();
        tx.patch::<OrderRecord>(format!("ord-{}", args.id), move |r| {
            r.title = title.clone();
        });
    }

    fn apply_optimistic(args: &Self::Args, tx: &mut OptimisticTx<'_, CborCodec>) {
        let key = format!("ord-{}", args.id);
        let expected_title = args.title.clone();
        with_probe(|p| {
            p.events.push("apply_query");
            let entity_updated = p
                .entities
                .get::<OrderRecord>(&key)
                .is_some_and(|r| r.title == expected_title)
                && p.entities.record_status::<OrderRecord>(&key).is_optimistic;
            if entity_updated {
                p.events.push("entity_visible_in_apply_query");
            }
        });
        let title = args.title.clone();
        let _ = tx.update_query::<GetOrderRecord>(&args.id, move |prev| OrderRecord {
            id: prev.id,
            title: title.clone(),
        });
    }

    fn on_settled(_args: &Self::Args, output: &Self::Output, entities: &EntityStore) {
        with_probe(|p| p.events.push("on_settled"));
        entities.upsert(OrderRecord {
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
struct OrderTransport {
    gates: Arc<Mutex<VecDeque<Arc<Gate>>>>,
}

impl OrderTransport {
    fn arm_gate(&self) -> Arc<Gate> {
        let g = Gate::new();
        self.gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Arc::clone(&g));
        g
    }
}

impl Transport for OrderTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let gates = Arc::clone(&self.gates);
        Box::pin(async move {
            let codec = CborCodec::default();
            if req.name != UpdateOrderRecord::NAME {
                return Err(TransportError::new("unexpected procedure"));
            }
            let gate = gates.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            if let Some(g) = gate {
                g.wait().await;
            }
            let args: UpdateOrderArgs = codec
                .decode_bounded(&req.body)
                .map_err(|e| TransportError::new(e.to_string()))?;
            let mut body = Vec::new();
            if args.fail {
                codec
                    .encode_into(&OrderErr::Rejected, &mut body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 403,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            codec
                .encode_into(
                    &OrderRecord {
                        id: args.id,
                        title: args.title,
                    },
                    &mut body,
                )
                .map_err(|e| TransportError::new(e.to_string()))?;
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: vec![Tag64::keyed("ord", args.id)],
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

fn attach_rollback_observer(
    client: &ErasedQueryClient,
    entities: &EntityStore,
    expected_baseline: &'static str,
    probe: &Arc<Mutex<OrderProbe>>,
) -> nativeview_query::EntitySubId {
    let client_cb = client.clone();
    let entities_cb = entities.clone();
    let probe_cb = Arc::clone(probe);
    entities.subscribe_record(
        RecordKey::new(OrderRecord::TABLE, "ord-1"),
        Some(Shared::new(move |_| {
            if !entities_cb.record_status::<OrderRecord>("ord-1").is_optimistic
                && entities_cb
                    .get::<OrderRecord>("ord-1")
                    .is_some_and(|r| r.title == expected_baseline)
            {
                let query_already_rolled_back = client_cb
                    .get_query_data::<GetOrderRecord>(&1)
                    .is_some_and(|q| q.title == expected_baseline);
                let mut g = probe_cb.lock().unwrap_or_else(|e| e.into_inner());
                g.events.push("entity_rolled_back");
                if query_already_rolled_back {
                    g.events.push("query_already_rolled_back");
                }
            }
        })),
    )
}

fn poll_once<F: core::future::Future>(fut: core::pin::Pin<&mut F>) -> Poll<F::Output> {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    fut.poll(&mut cx)
}

#[test]
fn use_optimistic_action_and_action_form_apply_entities_before_queries_matching_client() {
    let expected_err_trace = vec![
        "apply_entity",
        "apply_query",
        "entity_visible_in_apply_query",
        "entity_rolled_back",
        "query_already_rolled_back",
    ];
    let expected_ok_trace = vec![
        "apply_entity",
        "apply_query",
        "entity_visible_in_apply_query",
        "on_settled",
    ];

    // 1. Baseline: `QueryClient::execute_optimistic_action_with_entities` (Err + Ok).
    {
        let transport = OrderTransport::default();
        let client = erased_query_client_with_clock(
            transport.clone(),
            Shared::new(ManualClock::new(1_000)),
            QueryClientConfig::default(),
        );
        let entities = EntityStore::with_clock(client.clock());
        let h = client
            .subscribe::<GetOrderRecord>(&1, QueryOptions::default().stale_time_ms(60_000))
            .unwrap();
        client
            .set_query_data::<GetOrderRecord>(
                &1,
                OrderRecord {
                    id: 1,
                    title: "Baseline".into(),
                },
            )
            .unwrap();
        entities.upsert(OrderRecord {
            id: 1,
            title: "Baseline".into(),
        });

        let (_guard, probe) = ProbeGuard::install(entities.clone());
        let sub = attach_rollback_observer(&client, &entities, "Baseline", &probe);

        let err_args = UpdateOrderArgs {
            id: 1,
            title: "ClientErr".into(),
            fail: true,
        };
        let mut err_fut = core::pin::pin!(
            client.execute_optimistic_action_with_entities::<UpdateOrderRecord>(
                &err_args,
                &entities,
            )
        );
        assert!(matches!(poll_once(err_fut.as_mut()), Poll::Ready(Err(_))));
        assert_eq!(probe.lock().unwrap().events, expected_err_trace);

        probe.lock().unwrap().events.clear();
        let ok_args = UpdateOrderArgs {
            id: 1,
            title: "ClientOk".into(),
            fail: false,
        };
        let mut ok_fut = core::pin::pin!(
            client.execute_optimistic_action_with_entities::<UpdateOrderRecord>(
                &ok_args,
                &entities,
            )
        );
        assert!(matches!(poll_once(ok_fut.as_mut()), Poll::Ready(Ok(_))));
        assert_eq!(probe.lock().unwrap().events, expected_ok_trace);

        entities.unsubscribe_record(sub);
        client.unsubscribe(h);
    }

    // 2. `UseOptimisticAction::run` (`UseAction::run_default`) + `UseOptimisticAction::call`
    //    (`UseAction::call_default`, including Err, mid-flight cancel, and Ok) +
    //    `ActionForm::with_default_optimism`.
    let transport = OrderTransport::default();
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    let h = client
        .subscribe::<GetOrderRecord>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client
        .set_query_data::<GetOrderRecord>(
            &1,
            OrderRecord {
                id: 1,
                title: "Baseline".into(),
            },
        )
        .unwrap();
    entities.upsert(OrderRecord {
        id: 1,
        title: "Baseline".into(),
    });

    let (_guard, probe) = ProbeGuard::install(entities.clone());
    let sub = attach_rollback_observer(&client, &entities, "Baseline", &probe);

    let act_slot: Rc<RefCell<Option<UseOptimisticAction<UpdateOrderRecord>>>> =
        Rc::new(RefCell::new(None));
    let act_cap = Rc::clone(&act_slot);
    let client_mount = client.clone();
    let entities_mount = entities.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            *act_cap.borrow_mut() = Some(use_optimistic_action::<UpdateOrderRecord>());
            ActionForm::<UpdateOrderRecord>::new("/orders/update")
                .test_id("order-opt-form")
                .with_default_optimism()
                .child(Text("save"))
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = act_slot.borrow().expect("use_optimistic_action");

    // 2a. `UseOptimisticAction::run` on Err -> entity-first apply, symmetrical query-first rollback.
    probe.lock().unwrap().events.clear();
    let g_run_err = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateOrderArgs {
            id: 1,
            title: "RunErr".into(),
            fail: true,
        });
    });
    assert_eq!(
        probe.lock().unwrap().events,
        vec!["apply_entity", "apply_query", "entity_visible_in_apply_query"]
    );
    g_run_err.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(probe.lock().unwrap().events, expected_err_trace);

    // 2b. `UseOptimisticAction::call` on Err -> entity-first apply, symmetrical rollback.
    probe.lock().unwrap().events.clear();
    let g_call_err = transport.arm_gate();
    let mut call_err_fut = Box::pin(act.call(UpdateOrderArgs {
        id: 1,
        title: "CallErr".into(),
        fail: true,
    }));
    surface.run_in_runtime(|| {
        assert!(matches!(poll_once(call_err_fut.as_mut()), Poll::Pending));
    });
    assert_eq!(
        probe.lock().unwrap().events,
        vec!["apply_entity", "apply_query", "entity_visible_in_apply_query"]
    );
    g_call_err.open();
    surface.run_in_runtime(|| {
        assert!(matches!(poll_once(call_err_fut.as_mut()), Poll::Ready(Err(_))));
    });
    assert_eq!(probe.lock().unwrap().events, expected_err_trace);

    // 2c. `UseOptimisticAction::call` mid-flight cancellation (future drop) -> symmetrical rollback!
    probe.lock().unwrap().events.clear();
    let _g_cancel = transport.arm_gate();
    {
        let mut cancel_fut = Box::pin(act.call(UpdateOrderArgs {
            id: 1,
            title: "CallCancel".into(),
            fail: false,
        }));
        surface.run_in_runtime(|| {
            assert!(matches!(poll_once(cancel_fut.as_mut()), Poll::Pending));
        });
        surface.run_in_runtime(|| drop(cancel_fut));
    }
    assert_eq!(probe.lock().unwrap().events, expected_err_trace);

    // 2d. `ActionForm::with_default_optimism` on Err -> entity-first apply, symmetrical rollback.
    probe.lock().unwrap().events.clear();
    let g_form_err = transport.arm_gate();
    let form_node = surface
        .store()
        .get_by_test_id("order-opt-form")
        .expect("order-opt-form");
    let mut batch_err = EventBatchBuf::new();
    batch_err.push_form_submit(
        SurfaceId::ROOT,
        form_node,
        TimestampUs(1),
        "id=1&title=FormErr&fail=true",
    );
    assert!(surface.dispatch_events(batch_err.as_validated()));
    assert_eq!(
        probe.lock().unwrap().events,
        vec!["apply_entity", "apply_query", "entity_visible_in_apply_query"]
    );
    g_form_err.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(probe.lock().unwrap().events, expected_err_trace);

    // 2e. `ActionForm::with_default_optimism` on Ok -> entity-first apply + `on_settled`.
    probe.lock().unwrap().events.clear();
    let g_form_ok = transport.arm_gate();
    let mut batch_ok = EventBatchBuf::new();
    batch_ok.push_form_submit(
        SurfaceId::ROOT,
        form_node,
        TimestampUs(2),
        "id=1&title=FormOk",
    );
    assert!(surface.dispatch_events(batch_ok.as_validated()));
    g_form_ok.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(probe.lock().unwrap().events, expected_ok_trace);
    assert_eq!(
        entities.get::<OrderRecord>("ord-1").unwrap().title,
        "FormOk (settled)"
    );

    entities.unsubscribe_record(sub);
    client.unsubscribe(h);
}
