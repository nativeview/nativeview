#![cfg(not(target_arch = "wasm32"))]
//! Integration tests for `nativeview-widgets-dioxus` optional `app-rpc` feature wiring `#[widget_rpc]`
//! onto `DioxusQueryBridge::run_optimistic_action` via non-hook `try_consume_context` inside loops,
//! verifying real `OptimisticTx` patches, CBOR payload polarity, optimistic row-unmount survival,
//! and rollback on transport failure.

use core::future::Future;
use core::pin::Pin;
use core::task::{Poll, Waker};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_core_macro::{component, rsx};
use minicbor::{Decode, Encode};
use nativeview_abi::{EventBatchBuf, FrameId, NodeId as AbiNodeId, SurfaceId, TimestampUs};
use nativeview_codec::NvCodec;
use nativeview_dioxus::prelude::*;
use nativeview_query_dioxus::{erased_query_client, use_query, QueryClientProvider};
use nativeview_rpc::{Action, Procedure, Query, RawCall, RawReply, ReplyKind, Transport, TransportError};
use nativeview_store::NodeId;
use nativeview_ui::{Button, Col, Row, Switch};
use nativeview_widgets::{widget_rpc, RpcWidgetIntent, WidgetAction};
use nativeview_widgets_dioxus::{rpc_press_action_app_optimistic, rpc_toggle_action_app_optimistic};

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
enum ItemOp {
    Complete(u64),
    Toggle { id: u64, done: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct CompleteItemArgs {
    #[n(0)]
    id: u64,
    #[n(1)]
    done: bool,
}

struct ListItemsProc;

impl Procedure for ListItemsProc {
    const NAME: &'static str = "items.v1.list";
    type Effect = Query;
    type Args = ();
    type Output = Vec<u64>;
    type Error = String;
}

struct CompleteItemProc;

impl Procedure for CompleteItemProc {
    const NAME: &'static str = "items.v1.complete";
    type Effect = Action;
    type Args = CompleteItemArgs;
    type Output = bool;
    type Error = String;
}

#[widget_rpc(procedure = CompleteItemProc, reload = "items")]
fn complete_item(id: u64) -> RpcWidgetIntent<CompleteItemProc, ItemOp> {
    RpcWidgetIntent::new(CompleteItemArgs { id, done: true }).optimistic(ItemOp::Complete(id))
}

#[widget_rpc(procedure = CompleteItemProc, reload = "items")]
fn toggle_item(id: u64, #[toggle_value] done: bool) -> RpcWidgetIntent<CompleteItemProc, ItemOp> {
    RpcWidgetIntent::new(CompleteItemArgs { id, done }).optimistic(ItemOp::Toggle { id, done })
}

struct RecordingTransport {
    recorded_args: Arc<Mutex<Vec<CompleteItemArgs>>>,
    fail_actions: Arc<AtomicBool>,
    defer_actions: Arc<AtomicBool>,
    pending_wakers: Arc<Mutex<Vec<Waker>>>,
}

impl RecordingTransport {
    fn release_actions(defer_actions: &AtomicBool, wakers: &Mutex<Vec<Waker>>) {
        defer_actions.store(false, Ordering::SeqCst);
        let list = core::mem::take(&mut *wakers.lock().expect("lock pending wakers"));
        for w in list {
            w.wake();
        }
    }
}

impl Transport for RecordingTransport {
    fn call_raw<'a>(
        &'a self,
        call: RawCall,
    ) -> Pin<Box<dyn Future<Output = Result<RawReply, TransportError>> + Send + 'a>> {
        let recorded = Arc::clone(&self.recorded_args);
        let fail_flag = Arc::clone(&self.fail_actions);
        let defer_flag = Arc::clone(&self.defer_actions);
        let pending_wakers = Arc::clone(&self.pending_wakers);
        Box::pin(async move {
            if call.name == ListItemsProc::NAME {
                let mut out = Vec::new();
                minicbor::encode(vec![1u64, 2, 3], &mut out).expect("encode list");
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    body: out.into(),
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                });
            }
            core::future::poll_fn(|cx| {
                if defer_flag.load(Ordering::SeqCst) {
                    pending_wakers
                        .lock()
                        .expect("lock pending wakers")
                        .push(cx.waker().clone());
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;
            let decoded: CompleteItemArgs =
                minicbor::decode(&call.body).expect("decode CompleteItemArgs CBOR");
            recorded
                .lock()
                .expect("lock recorded args")
                .push(decoded);
            if fail_flag.load(Ordering::SeqCst) {
                return Err(TransportError::network("simulated offline"));
            }
            let mut out = Vec::new();
            minicbor::encode(true, &mut out).expect("encode bool");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                body: out.into(),
                invalidated_tags: Vec::new(),
                invalidate_all: false,
            })
        })
    }
}

#[derive(Clone)]
struct TestAppCtx {
    client: nativeview_query_dioxus::ErasedQueryClient,
}

#[component]
fn LoopRpcScreen() -> Element {
    let ctx: TestAppCtx = dioxus_core::consume_context();
    rsx! {
        QueryClientProvider {
            client: ctx.client.clone(),
            LoopRpcBody {}
        }
    }
}

#[component]
fn LoopRpcBody() -> Element {
    let q = use_query::<ListItemsProc>(());
    let items: Vec<u64> = q.data().map(|s| (*s).clone()).unwrap_or_default();

    rsx! {
        Col {
            // Rendering inside a loop MUST NOT panic; optimistic Complete removes the row
            // immediately while the provider-scoped RPC continues to completion!
            for id in items {
                Row {
                    key: "{id}",
                    Button {
                        test_id: Some(format!("rpc-btn-{id}")),
                        action: Some(rpc_press_action_app_optimistic(
                            complete_item(id),
                            move |op, tx| {
                                if let ItemOp::Complete(done_id) = *op {
                                    let _ = tx.update_query::<ListItemsProc>(&(), move |list| {
                                        list.iter().copied().filter(|&x| x != done_id).collect()
                                    });
                                }
                            },
                        )),
                        "Complete {id}"
                    }
                    Switch {
                        test_id: Some(format!("rpc-sw-{id}")),
                        checked: false,
                        label: Some(format!("Item {id}")),
                        action: Some(rpc_toggle_action_app_optimistic(
                            toggle_item(id),
                            move |op, tx| {
                                if let ItemOp::Toggle { id: tid, done } = *op && done {
                                    let _ = tx.update_query::<ListItemsProc>(&(), move |list| {
                                        list.iter().copied().filter(|&x| x != tid).collect()
                                    });
                                }
                            },
                        )),
                    }
                }
            }
        }
    }
}

#[test]
fn app_rpc_optimistic_row_unmount_survival_cbor_polarity_and_rollback() {
    let recorded_args = Arc::new(Mutex::new(Vec::new()));
    let fail_actions = Arc::new(AtomicBool::new(false));
    let defer_actions = Arc::new(AtomicBool::new(true));
    let pending_wakers = Arc::new(Mutex::new(Vec::new()));
    let client = erased_query_client(RecordingTransport {
        recorded_args: Arc::clone(&recorded_args),
        fail_actions: Arc::clone(&fail_actions),
        defer_actions: Arc::clone(&defer_actions),
        pending_wakers: Arc::clone(&pending_wakers),
    });

    let mut surface = DioxusSurface::new_with_context(
        SurfaceId::new(101, 0),
        LoopRpcScreen,
        TestAppCtx {
            client: client.clone(),
        },
    );
    let waker = noop_waker();
    let _ = surface.reconcile(FrameId(1));
    for f in 2..=5 {
        let _ = surface.poll_work(&waker);
        let _ = surface.reconcile(FrameId(f));
    }

    // 1. Click `rpc-btn-2` and `rpc-sw-3` while transport is deferred -> optimistic patches
    //    immediately unmount rows 2 & 3 BEFORE the RPCs finish; releasing the transport afterwards
    //    proves provider-scoped RPCs survive row unmount with exact CBOR polarity.
    let btn2 = find_test_id(surface.store(), "rpc-btn-2").expect("rpc-btn-2 loaded from query");
    let sw3 = find_test_id(surface.store(), "rpc-sw-3").expect("rpc-sw-3 loaded from query");
    assert!(surface.store().has::<WidgetAction>(btn2));
    assert!(surface.store().has::<WidgetAction>(sw3));

    let sid = surface.surface_id();
    let mut ev = EventBatchBuf::new();
    ev.push_press(sid, AbiNodeId::from_raw_or_null(btn2.raw()), TimestampUs(0), 1.0, 1.0);
    ev.push_press(sid, AbiNodeId::from_raw_or_null(sw3.raw()), TimestampUs(0), 1.0, 1.0);
    assert!(surface.dispatch_events(ev.as_validated()), "press events must be handled");
    let _ = surface.reconcile(FrameId(6));
    // Rows 2 and 3 unmounted immediately by synchronous optimistic patch while RPCs are in flight!
    assert!(find_test_id(surface.store(), "rpc-btn-2").is_none());
    assert!(find_test_id(surface.store(), "rpc-sw-3").is_none());
    assert!(recorded_args.lock().unwrap().is_empty(), "RPCs must still be in flight during unmount");

    RecordingTransport::release_actions(&defer_actions, &pending_wakers);
    for f in 7..=10 {
        let _ = surface.poll_work(&waker);
        let _ = surface.reconcile(FrameId(f));
    }

    let args = recorded_args.lock().unwrap().clone();
    assert_eq!(
        args,
        vec![
            CompleteItemArgs { id: 2, done: true },
            CompleteItemArgs { id: 3, done: true },
        ],
        "both provider-scoped RPCs must survive optimistic row unmount with exact CBOR polarity"
    );

    // 2. Transport error rolls back optimistic removal of row 1!
    defer_actions.store(true, Ordering::SeqCst);
    fail_actions.store(true, Ordering::SeqCst);
    let btn1 = find_test_id(surface.store(), "rpc-btn-1").expect("rpc-btn-1");
    let mut ev2 = EventBatchBuf::new();
    ev2.push_press(sid, AbiNodeId::from_raw_or_null(btn1.raw()), TimestampUs(0), 1.0, 1.0);
    assert!(surface.dispatch_events(ev2.as_validated()), "press event must be handled");
    let _ = surface.reconcile(FrameId(11));
    assert!(
        find_test_id(surface.store(), "rpc-btn-1").is_none(),
        "row 1 optimistically hidden before transport failure"
    );

    RecordingTransport::release_actions(&defer_actions, &pending_wakers);
    for f in 12..=15 {
        let _ = surface.poll_work(&waker);
        let _ = surface.reconcile(FrameId(f));
    }
    assert!(
        find_test_id(surface.store(), "rpc-btn-1").is_some(),
        "TransportError must roll back optimistic removal and restore row 1"
    );
}

fn find_test_id(store: &nativeview_store::NodeStore, target: &str) -> Option<NodeId> {
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if store
            .try_row::<nativeview_tables::tables::DebugId>(id)
            .is_some_and(|d| d.test_id() == target)
        {
            return Some(id);
        }
    }
    None
}

fn noop_waker() -> core::task::Waker {
    use core::task::{RawWaker, RawWakerVTable, Waker};
    unsafe fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(core::ptr::null(), &VTABLE)
    }
    unsafe fn noop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    // SAFETY: vtable functions are pure no-ops on null data.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}
