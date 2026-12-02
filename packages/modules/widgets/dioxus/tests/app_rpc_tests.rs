//! Integration tests for `nve-widgets-dioxus` optional `app-rpc` feature wiring `#[widget_rpc]`
//! onto `DioxusQueryBridge` via non-hook `try_consume_context` inside the invoke closure (safe
//! inside loops, zero Rules-of-Hooks panics).

use core::future::Future;
use core::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dioxus_core_macro::{component, rsx};
use minicbor::{Decode, Encode};
use nve_abi::{EventBatchBuf, FrameId, NodeId as AbiNodeId, SurfaceId, TimestampUs};
use nve_codec::NveCodec;
use nve_dioxus::prelude::*;
use nve_query_dioxus::{erased_query_client, QueryClientProvider};
use nve_rpc::{Action, Procedure, RawCall, RawReply, ReplyKind, Transport, TransportError};
use nve_store::NodeId;
use nve_ui::{Button, Col, Row, Switch};
use nve_widgets::{widget_rpc, RpcWidgetIntent, WidgetAction};
use nve_widgets_dioxus::{rpc_press_action_app_optimistic, rpc_toggle_action_app_optimistic};

#[derive(Debug, Clone, PartialEq, Eq, NveCodec)]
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

struct CountingTransport {
    calls: Arc<AtomicUsize>,
}

impl Transport for CountingTransport {
    fn call_raw<'a>(
        &'a self,
        _call: RawCall,
    ) -> Pin<Box<dyn Future<Output = Result<RawReply, TransportError>> + Send + 'a>> {
        let calls = Arc::clone(&self.calls);
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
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
    client: nve_query_dioxus::ErasedQueryClient,
    optimistic_hits: Arc<AtomicUsize>,
}

#[component]
fn LoopRpcScreen() -> Element {
    let ctx: TestAppCtx = dioxus_core::consume_context();
    let opt_hits = Arc::clone(&ctx.optimistic_hits);

    rsx! {
        QueryClientProvider {
            client: ctx.client.clone(),
            Col {
                // Rendering inside a loop MUST NOT panic (non-hook `try_consume_context` inside invoke).
                for id in 1u64..=3u64 {
                    Row {
                        key: "{id}",
                        Button {
                            test_id: Some(format!("rpc-btn-{id}")),
                            action: Some(rpc_press_action_app_optimistic(
                                complete_item(id),
                                {
                                    let hits = Arc::clone(&opt_hits);
                                    move |_op, _tx| {
                                        hits.fetch_add(1, Ordering::SeqCst);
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
                                {
                                    let hits = Arc::clone(&opt_hits);
                                    move |_op, _tx| {
                                        hits.fetch_add(1, Ordering::SeqCst);
                                    }
                                },
                            )),
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn app_rpc_adapters_execute_optimistically_via_query_bridge_inside_loops() {
    let transport_calls = Arc::new(AtomicUsize::new(0));
    let optimistic_hits = Arc::new(AtomicUsize::new(0));
    let client = erased_query_client(CountingTransport {
        calls: Arc::clone(&transport_calls),
    });

    let mut surface = DioxusSurface::new_with_context(
        SurfaceId::new(101, 0),
        LoopRpcScreen,
        TestAppCtx {
            client,
            optimistic_hits: Arc::clone(&optimistic_hits),
        },
    );
    let _ = surface.reconcile(FrameId(1));

    let btn2 = find_test_id(surface.store(), "rpc-btn-2").expect("rpc-btn-2");
    let sw3 = find_test_id(surface.store(), "rpc-sw-3").expect("rpc-sw-3");
    assert!(surface.store().has::<WidgetAction>(btn2));
    assert!(surface.store().has::<WidgetAction>(sw3));

    // Click btn2 and sw3: both must run optimistic callbacks synchronously & spawn RPC calls.
    let sid = surface.surface_id();
    let mut ev = EventBatchBuf::new();
    ev.push_press(
        sid,
        AbiNodeId::from_raw_or_null(btn2.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    ev.push_press(
        sid,
        AbiNodeId::from_raw_or_null(sw3.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    surface.dispatch_events(ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let waker = noop_waker();
    for _ in 0..4 {
        let _ = surface.poll_work(&waker);
        let _ = surface.reconcile(FrameId(3));
    }

    assert_eq!(optimistic_hits.load(Ordering::SeqCst), 2);
    assert_eq!(transport_calls.load(Ordering::SeqCst), 2);
}

fn find_test_id(store: &nve_store::NodeStore, target: &str) -> Option<NodeId> {
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if store
            .try_row::<nve_tables::tables::DebugId>(id)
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
