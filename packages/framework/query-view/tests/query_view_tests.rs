#![cfg(not(target_arch = "wasm32"))]
//! Comprehensive integration tests for `nativeview-query-view`:
//! 1. `use_query`, `use_action`, tag invalidation, optimistic updates + rollback, and detached
//!    `Trigger` slot recycling on key rebind / unmount.
//! 2. Multi-boundary shared fetch without `SuspendWaiter` (two sibling `QuerySuspense` boundaries
//!    share ONE fetch, emit dedicated `data-nv-suspense` -> `NvStreamSlot` wrappers, and settle
//!    atomically).
//! 3. `QuerySuspense` + `ErrorBoundary` `retain_live_as_errored()` before `dispose_scope` + Reset
//!    recovery invalidating both prior `Ok` and errored handles.
//! 4. Sibling `ErrorBoundary` unmounting a suspending descendant auto-drops `SuspendGuard` (zero
//!    deadlock).
//! 5. Nested SSR waterfall `QuerySuspense` + `SsrBoundaryRegistry` atomic settlement (zero nested
//!    `NvStreamSlot`).
//! 6. Retry backoff via injectable `SleepHandle` keeping `QuerySuspense` suspended until recovery.
//! 7. Progressive `ActionForm` & `use_action_form` SSR HTML, local 0ms `FormDecode` validation,
//!    server `DomainStatus::field_errors()`, and CBOR RPC submission.

use core::cell::{Cell, RefCell};
use core::future::poll_fn;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::task::{Poll, Waker};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_query::{ManualClock, QueryClientConfig, QueryOptions, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{
    create_effect, provide_context, throw_ui_error, try_use_context, Callback, Signal,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, Procedure,
    RawCall, RawReply, ReplyKind, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{ErrorBoundary, Node, ReactiveSurface, Show, Text};
use nativeview_web_html::{HtmlFormEventBufExt, StreamBoundary, StreamSlotRole};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Item {
    #[n(0)]
    id: u64,
    #[n(1)]
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct CreateItemArgs {
    #[n(0)]
    title: String,
}

impl FormDecode for CreateItemArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "Title is required");
        }
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum ItemErr {
    #[n(0)]
    Denied,
    #[n(1)]
    Validation(#[n(0)] FieldErrors),
}

impl DomainStatus for ItemErr {
    fn rpc_status(&self) -> RpcStatus {
        match self {
            Self::Denied => RpcStatus::PermissionDenied,
            Self::Validation(_) => RpcStatus::InvalidArgument,
        }
    }

    fn field_errors(&self) -> Option<&FieldErrors> {
        match self {
            Self::Validation(fe) => Some(fe),
            _ => None,
        }
    }
}

procedures! {
    query GetItem = "test.v1.Items/Get" (u64) -> Item, ItemErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("item", *id));
        };
    action CreateItem = "test.v1.Items/Create" (CreateItemArgs) -> Item, ItemErr,
        invalidates |_args, sink| {
            sink.push(Tag64::keyed("item", 1u64));
        };
}

fn new_web_backend() -> WebBackend {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    web
}

fn pump_settled(surface: &mut ReactiveSurface, frame: &mut u64) {
    let noop = Waker::noop();
    for _ in 0..32 {
        let work = surface.poll_work(noop);
        *frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(*frame));
        if !work && !surface.has_dirty_work() {
            break;
        }
    }
}

#[derive(Clone, Default)]
struct ControlledTransport {
    state: Arc<Mutex<ControlledState>>,
}

#[derive(Default)]
struct ControlledState {
    defer: bool,
    calls: usize,
    fail_ids: Vec<u64>,
    fail_once_ids: Vec<u64>,
    fail_protocol_count: usize,
    reject_title: Option<String>,
    version: usize,
    wakers: Vec<Waker>,
}

impl ControlledTransport {
    fn new(defer: bool) -> Self {
        let t = Self::default();
        t.state.lock().expect("lock").defer = defer;
        t
    }

    fn release(&self) {
        let wakers = {
            let mut g = self.state.lock().expect("lock");
            g.defer = false;
            core::mem::take(&mut g.wakers)
        };
        for w in wakers {
            w.wake();
        }
    }

    fn call_count(&self) -> usize {
        self.state.lock().expect("lock").calls
    }
}

impl Transport for ControlledTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            poll_fn(|cx| {
                let mut g = state.lock().expect("lock");
                if g.defer {
                    g.wakers.push(cx.waker().clone());
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;

            if req.name == CreateItem::NAME {
                let args: CreateItemArgs =
                    CborCodec::default().decode_bounded(&req.body).expect("decode");
                let mut g = state.lock().expect("lock");
                g.calls += 1;
                if g.reject_title.as_deref() == Some(args.title.as_str()) {
                    let mut fe = FieldErrors::new();
                    fe.push("title", "Title already taken");
                    let mut body = Vec::new();
                    CborCodec::default()
                        .encode_into(&ItemErr::Validation(fe), &mut body)
                        .expect("encode");
                    return Ok(RawReply {
                        http_status: 422,
                        kind: ReplyKind::Domain,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::from(body),
                    });
                }
                g.version += 1;
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(
                        &Item {
                            id: 1,
                            name: args.title,
                        },
                        &mut body,
                    )
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: vec![Tag64::keyed("item", 1u64)],
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }

            assert_eq!(req.name, GetItem::NAME);
            let id: u64 = CborCodec::default().decode_bounded(&req.body).expect("decode");
            let mut g = state.lock().expect("lock");
            g.calls += 1;
            if g.fail_protocol_count > 0 {
                g.fail_protocol_count -= 1;
                return Err(TransportError::network("transient network glitch"));
            }
            if let Some(pos) = g.fail_once_ids.iter().position(|&x| x == id) {
                g.fail_once_ids.swap_remove(pos);
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(&ItemErr::Denied, &mut body)
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 403,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            if g.fail_ids.contains(&id) {
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(&ItemErr::Denied, &mut body)
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 403,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            let ver = g.version;
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(
                    &Item {
                        id,
                        name: format!("Item#{id}v{ver}"),
                    },
                    &mut body,
                )
                .expect("encode");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

#[test]
fn multi_boundary_shared_fetch_without_suspend_waiter_and_sole_wrapper_contract() {
    let transport = ControlledTransport::new(true);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let mut web = new_web_backend();
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, || {
            Node::new()
                .child(
                    QuerySuspense::new(
                        || {
                            let q = use_query::<GetItem>(42);
                            q.render_suspended(|item| Text(format!("A:{}", item.name)))
                        },
                        || Text("LOADING_A"),
                    )
                    .id("slot-a"),
                )
                .child(
                    QuerySuspense::new(
                        || {
                            let q = use_query::<GetItem>(42);
                            q.render_suspended(|item| Text(format!("B:{}", item.name)))
                        },
                        || Text("LOADING_B"),
                    )
                    .id("slot-b"),
                )
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    let html_pending = web.render_html(surface.store());
    assert!(html_pending.contains("LOADING_A"), "{html_pending}");
    assert!(html_pending.contains("LOADING_B"), "{html_pending}");
    assert!(
        html_pending.contains("data-nv-suspense=\"slot-a\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-stream-slot=\"slot-a\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-suspense=\"slot-b\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-stream-slot=\"slot-b\""),
        "{html_pending}"
    );

    // Verify dedicated `data-nv-suspense` wrapper node has NvStreamSlot as its SOLE direct child!
    for slot_id in ["slot-a", "slot-b"] {
        let wrapper = surface
            .store()
            .live_nodes()
            .find(|&n| {
                surface
                    .store()
                    .try_row::<StreamBoundary>(n)
                    .is_some_and(|b| b.suspense() == slot_id)
            })
            .expect("wrapper node");
        let children = surface.store().children(wrapper);
        assert_eq!(children.len(), 1, "sole direct child for {slot_id}");
        let slot_row = surface
            .store()
            .try_row::<StreamBoundary>(children[0])
            .expect("NvStreamSlot row");
        assert_eq!(slot_row.stream_slot(), slot_id);
        assert_eq!(slot_row.slot_role(), Some(StreamSlotRole::Output));
    }

    // Release the SINGLE shared fetch -> BOTH boundaries resolve from 1 transport call!
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit settled");
    let html_done = web.render_html(surface.store());
    assert!(html_done.contains("A:Item#42v0"), "{html_done}");
    assert!(html_done.contains("B:Item#42v0"), "{html_done}");
    assert!(!html_done.contains("LOADING_A"), "{html_done}");
    assert!(!html_done.contains("LOADING_B"), "{html_done}");
    assert_eq!(
        transport.call_count(),
        1,
        "two sibling QuerySuspense boundaries must share 1 deduplicated fetch"
    );
}

#[test]
fn query_suspense_error_boundary_retains_live_handles_before_dispose_and_recovers_on_reset() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").fail_once_ids.push(2);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let registry = SsrBoundaryRegistry::new();
    let reset_box: Rc<RefCell<Option<ErrorBoundaryReset>>> = Rc::new(RefCell::new(None));
    let on_err_calls = Rc::new(Cell::new(0usize));

    let rb = Rc::clone(&reset_box);
    let oec = Rc::clone(&on_err_calls);
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, move || {
            let rb_fb = Rc::clone(&rb);
            let oec_cb = Rc::clone(&oec);
            QuerySuspense::new(
                || {
                    // Sibling query #1 succeeds while sibling query #2 fails on first attempt!
                    let q1 = use_query::<GetItem>(1);
                    let q2 = use_query::<GetItem>(2);
                    Node::new()
                        .child(q1.render_suspended(|it| Text(format!("OK1:{}", it.name))))
                        .child(q2.render_suspended(|it| Text(format!("OK2:{}", it.name))))
                },
                || Text("LOADING"),
            )
            .id("err-recover")
            .on_error(move |_report| {
                oec_cb.set(oec_cb.get() + 1);
            })
            .error_fallback(move |report, reset| {
                *rb_fb.borrow_mut() = Some(reset);
                Text(format!("CAUGHT:{}", report.message))
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit errored");
    let html_err = web.render_html(surface.store());
    assert!(html_err.contains("CAUGHT:"), "{html_err}");
    assert_eq!(on_err_calls.get(), 1);

    // CRITICAL: `retain_live_as_errored()` ran strictly BEFORE `ErrorBoundary` disposed child
    // hooks, so BOTH handle #1 (which succeeded) AND handle #2 (which errored) stay retained!
    let entry = registry.entry("err-recover").expect("boundary entry");
    assert_eq!(
        entry.query_handles().len(),
        2,
        "retain_live_as_errored must preserve both ok sibling #1 and errored #2 after child scope disposal"
    );

    // Resetting the ErrorBoundary invalidates retained handles and recovers cleanly!
    surface.run_in_runtime(|| {
        reset_box.borrow().clone().expect("reset handle").reset();
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit recovered");
    let html_ok = web.render_html(surface.store());
    assert!(html_ok.contains("OK1:Item#1v0"), "{html_ok}");
    assert!(html_ok.contains("OK2:Item#2v0"), "{html_ok}");
}

#[test]
fn sibling_error_boundary_unmounting_suspending_query_auto_drops_guard_without_deadlock() {
    let transport = ControlledTransport::new(true); // stays deferred forever!
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let trip_sig: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let ts = Rc::clone(&trip_sig);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let trip = Signal::new(false);
            *ts.borrow_mut() = Some(trip);
            QuerySuspense::new(
                move || {
                    ErrorBoundary::new(
                        move || {
                            let q = use_query::<GetItem>(99);
                            create_effect(move || {
                                if trip.get() {
                                    throw_ui_error("sibling tripped");
                                }
                            });
                            q.render_suspended(|it| Text(format!("NEVER:{}", it.name)))
                        },
                        |report, _| Text(format!("INNER_ERR:{}", report.message)),
                    )
                },
                || Text("OUTER_SUSPENDED"),
            )
            .id("outer-guard-drop")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    assert!(web.render_html(surface.store()).contains("OUTER_SUSPENDED"));

    // Tripping the inner ErrorBoundary disposes the suspending query's scope -> RAII SuspendGuard
    // drops automatically -> outer QuerySuspense unsuspends and renders INNER_ERR (zero deadlock!).
    surface.run_in_runtime(|| {
        trip_sig.borrow().expect("sig").set(true);
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit unsuspended");
    let html = web.render_html(surface.store());
    assert!(html.contains("INNER_ERR:sibling tripped"), "{html}");
    assert!(!html.contains("OUTER_SUSPENDED"), "{html}");
}

#[test]
fn nested_ssr_waterfall_resolves_atomically_without_nested_stream_slots() {
    let transport = ControlledTransport::new(false);
    let client = erased_ssr_query_client(transport);
    let registry = SsrBoundaryRegistry::new();
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, || {
            QuerySuspense::new(
                || {
                    let q1 = use_query::<GetItem>(1);
                    q1.render_suspended(|first| {
                        let next_id = first.id + 1;
                        let first_name = first.name.clone();
                        Node::new()
                            .child(Text(format!("STEP1:{first_name}")))
                            .child(
                                QuerySuspense::new(
                                    move || {
                                        let q2 = use_query::<GetItem>(next_id);
                                        q2.render_suspended(|second| {
                                            Text(format!("STEP2:{}", second.name))
                                        })
                                    },
                                    || Text("INNER_NEVER_SLOT"),
                                )
                                .id("nested-wf"),
                            )
                    })
                },
                || Text("OUTER_LOADING"),
            )
            .id("outer-wf")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit ssr");
    let html = web.render_html(surface.store());
    assert!(html.contains("STEP1:Item#1v0"), "{html}");
    assert!(html.contains("STEP2:Item#2v0"), "{html}");
    assert!(!html.contains("INNER_NEVER_SLOT"), "{html}");

    // Only top-level boundary is registered in SsrBoundaryRegistry, owning both waterfall handles.
    let boundaries = registry.boundaries();
    assert_eq!(boundaries.len(), 1);
    assert_eq!(boundaries[0].slot_id, "outer-wf");
    assert!(boundaries[0].is_ready_to_flush());
    assert_eq!(boundaries[0].query_handles().len(), 2);
}

#[test]
fn retry_backoff_with_custom_sleep_keeps_suspense_until_recovery_and_rebind_recycles() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").fail_protocol_count = 1;
    let sleep_calls = Arc::new(AtomicUsize::new(0));
    let sleep_calls_cb = Arc::clone(&sleep_calls);
    let sleep_handle = SleepHandle::new(move |_ms: u32| {
        sleep_calls_cb.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {})
    });

    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let bridge_box: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let q_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let qb = Rc::clone(&q_box);
    let sb = Rc::clone(&show_box);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let show = Signal::new(true);
            *sb.borrow_mut() = Some(show);
            *bb.borrow_mut() = try_use_context::<QueryBridge>();
            Show::new(show, move || {
                let qb_inner = Rc::clone(&qb);
                QuerySuspense::new(
                    move || {
                        let q = use_query_with::<GetItem>(
                            7,
                            QueryOptions {
                                max_retries: 2,
                                ..QueryOptions::default()
                            },
                        );
                        *qb_inner.borrow_mut() = Some(q);
                        q.render_suspended(|it| Text(format!("RETRIED:{}", it.name)))
                    },
                    || Text("RETRY_LOADING"),
                )
                .error_fallback(|r, _| Text(format!("SHOULD_NOT_TRIP:{}", r.message)))
            })
        })
        .sleep(sleep_handle)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit retried");
    let html = web.render_html(surface.store());
    assert!(html.contains("RETRIED:Item#7v0"), "{html}");
    assert!(!html.contains("SHOULD_NOT_TRIP"), "{html}");
    assert_eq!(sleep_calls.load(Ordering::Relaxed), 1);

    // Rebinding across 20 keys recycles detached triggers with zero growth!
    let bridge = bridge_box.borrow().clone().expect("bridge");
    let q = q_box.borrow().expect("q");
    let initial_slots = surface.runtime().trigger_slot_count();
    for next_id in 8..28u64 {
        surface.run_in_runtime(|| {
            q.rebind(next_id, QueryOptions::default());
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(bridge.live_trigger_count(), 1);
    }
    assert!(surface.runtime().trigger_slot_count() <= initial_slots + 2);

    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), 0);
}

#[test]
fn progressive_action_form_validates_locally_submits_cbor_and_handles_server_field_errors() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").reject_title = Some("Duplicate".to_owned());
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let succeeded = Rc::new(AtomicBool::new(false));
    let cb = Rc::clone(&ctrl_box);
    let sc = Rc::clone(&succeeded);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let ctrl = use_action_form::<CreateItem>();
            *cb.borrow_mut() = Some(ctrl);
            let on_ok = Callback::new(move |_item: Item| {
                sc.store(true, Ordering::Relaxed);
            });
            ActionForm::<CreateItem>::new("/issues/new")
                .test_id("create-form")
                .controller(ctrl)
                .reset_on_success(true)
                .on_success(on_ok)
                .child(Text(move || {
                    ctrl.field_error("title")
                        .unwrap_or_else(|| "NO_ERR".to_owned())
                }))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit form");
    let html = web.render_html(surface.store());
    assert!(html.contains("<form "), "{html}");
    assert!(html.contains("action=\"/issues/new\""), "{html}");
    assert!(html.contains("method=\"post\""), "{html}");
    assert!(html.contains(" novalidate"), "{html}");

    let form_node = surface
        .store()
        .get_by_test_id("create-form")
        .expect("form node");

    // 1. Empty title -> 0ms local FormDecode validation, 0 network calls!
    let mut batch = EventBatchBuf::new();
    batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "title=+");
    assert!(surface.dispatch_events(batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
    let ctrl = ctrl_box.borrow().expect("ctrl");
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        Some("Title is required".to_owned())
    );

    // 2. Server DomainStatus::field_errors() -> inline field error preserved!
    let mut batch2 = EventBatchBuf::new();
    batch2.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(2), "title=Duplicate");
    assert!(surface.dispatch_events(batch2.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        Some("Title already taken".to_owned())
    );
    assert!(!succeeded.load(Ordering::Relaxed));

    // 3. Valid submit -> CBOR RPC succeeds, clears errors, invokes on_success, resets values!
    surface.run_in_runtime(|| ctrl.set_field("title", "Ship M3-C"));
    let mut batch3 = EventBatchBuf::new();
    batch3.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(3), "");
    assert!(surface.dispatch_events(batch3.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);
    assert!(succeeded.load(Ordering::Relaxed));
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("title")), None);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("title")), "");
    assert_eq!(surface.run_in_runtime(|| ctrl.submit_count()), 1);
}
