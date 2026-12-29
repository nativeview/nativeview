#![cfg(feature = "devtools")]

use core::future::Future;
use core::task::{Context, Poll, Waker};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_rpc::{
    call, procedures, rpc_devtools_plugin, BoxFuture, DevToolsRpcTransport, RawCall, RawReply,
    ReplyKind, RpcDevToolsRecorder, RpcError, Tag64, Transport, TransportError, TransportErrorKind,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::count_allocs;
use nativeview_test_support::text::has_live_text;
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

nativeview_test_support::install_counting_allocator!();

procedures! {
    query Echo = "demo.v1.Echo/Ping" (u32) -> u32, ();
    action Mutate = "demo.v1.Echo/Mutate" (u32) -> u32, ();
}

struct MockTransport {
    tags: Vec<Tag64>,
    invalidate_all: bool,
}

impl Transport for MockTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let tags = self.tags.clone();
        let invalidate_all = self.invalidate_all;
        Box::pin(async move {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: tags,
                invalidate_all,
                body: req.body,
            })
        })
    }
}

fn block_on_ready<F: Future>(fut: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(out) => Some(out),
        Poll::Pending => None,
    }
    .expect("expected mock future to resolve immediately")
}

fn make_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    }
}

fn click_test_id(
    host: &mut ReactiveSurface,
    plugin: &mut dyn DevToolsPlugin,
    pctx: &PluginInspectContext<'_>,
    pending_ev: &Rc<RefCell<Option<PluginUiEvent>>>,
    frame_slot: &Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>>,
    test_id: &str,
    frame_num: u64,
) {
    let btn_local = host
        .store()
        .live_nodes()
        .find(|&id| host.store().try_row::<DebugId>(id).is_some_and(|d| d.test_id() == test_id))
        .expect("mirrored test_id not found");

    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::from_raw_or_null(1),
        btn_local,
        TimestampUs(frame_num * 10),
        4.0,
        4.0,
    );
    host.dispatch_events(batch.as_validated());

    let forwarded = pending_ev
        .borrow_mut()
        .take()
        .expect("expected forwarded PluginUiEvent");
    let delta = plugin
        .dispatch_ui_event(&forwarded, pctx)
        .expect("plugin dispatch_ui_event delta");
    assert!(!delta.reset);
    host.run_in_runtime(|| {
        frame_slot.get().expect("frame_slot initialized").set(Some(delta));
    });
    host.reconcile(FrameId(frame_num));
}

#[test]
fn devtools_rpc_transport_records_calls_tags_and_simulates_faults() {
    let tag = Tag64::of("items.list");
    let rec = Arc::new(RpcDevToolsRecorder::with_capacity(8));
    let transport = DevToolsRpcTransport::new(
        MockTransport {
            tags: vec![tag],
            invalidate_all: false,
        },
        Arc::clone(&rec),
    );

    // 1. Successful call captures procedure, status, reply_kind, bytes, and tags.
    let reply = block_on_ready(call::<Mutate>(&transport, &42)).expect("mutate ok");
    assert_eq!(reply.value, 42);
    assert_eq!(rec.len(), 1);
    let e0 = &rec.entries()[0];
    assert_eq!(e0.procedure, "demo.v1.Echo/Mutate");
    assert_eq!(e0.http_status, Some(200));
    assert_eq!(e0.reply_kind, Some(ReplyKind::Ok));
    assert_eq!(e0.invalidated_tags, vec![tag]);
    assert!(!e0.invalidate_all);
    assert!(e0.error.is_none());

    // 2. One-shot `fail_next` fails the next call and automatically disarms.
    rec.set_fail_next(true);
    let err = block_on_ready(call::<Echo>(&transport, &7)).unwrap_err();
    match err {
        RpcError::Transport(te) => assert_eq!(te.kind, TransportErrorKind::Network),
        other => panic!("expected transport error, got {other:?}"),
    }
    assert!(!rec.is_fail_next(), "fail_next must auto-reset after one call");
    assert!(block_on_ready(call::<Echo>(&transport, &8)).is_ok());

    // 3. Offline simulation returns TransportErrorKind::Offline.
    rec.set_offline(true);
    let off_err = block_on_ready(call::<Echo>(&transport, &9)).unwrap_err();
    match off_err {
        RpcError::Transport(te) => assert_eq!(te.kind, TransportErrorKind::Offline),
        other => panic!("expected offline error, got {other:?}"),
    }

    // 4. Force 503 returns Protocol error with status Unavailable.
    rec.set_offline(false);
    rec.set_force_status(Some(503));
    let proto_err = block_on_ready(call::<Echo>(&transport, &10)).unwrap_err();
    match proto_err {
        RpcError::Protocol { status, .. } => assert_eq!(status.http_status(), 503),
        other => panic!("expected protocol 503, got {other:?}"),
    }
    assert_eq!(rec.len(), 5);
}

#[test]
fn rpc_devtools_plugin_headless_and_ui_roundtrip() {
    let tag = Tag64::keyed("issue", 7);
    let rec = Arc::new(RpcDevToolsRecorder::new());
    let transport = DevToolsRpcTransport::new(
        MockTransport {
            tags: vec![tag],
            invalidate_all: true,
        },
        Arc::clone(&rec),
    );
    let _ = block_on_ready(call::<Mutate>(&transport, &99)).expect("mutate ok");

    let mut plugin = rpc_devtools_plugin(Arc::clone(&rec));
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.rpc");
    assert_eq!(meta.title, "RPC");
    assert_eq!(meta.category, "network");
    assert!(meta.has_ui);
    assert!(meta.actions.iter().any(|a| a.name == "set_offline"));
    assert!(meta.actions.iter().any(|a| a.name == "fail_next"));
    assert!(meta.actions.iter().any(|a| a.name == "clear"));

    let inspected = NodeStore::new();
    let pctx = make_ctx(&inspected);

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("total"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("ok_count"), Some(&PluginValue::Int(1)));

    // Mount UI and mirror via PluginSurfaceView.
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("rpc-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    assert!(has_live_text(host.store(), "demo.v1.Echo/Mutate"));
    assert!(has_live_text(host.store(), "INVALIDATE *"));
    assert!(has_live_text(host.store(), &format!("tag:{tag}")));

    // Click Offline chip in mirrored UI.
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, "nv-rpc-offline", 2);
    assert!(rec.is_offline());
    assert!(has_live_text(host.store(), "OFFLINE"));

    // Toggle Offline back off, then click Fail Next chip.
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, "nv-rpc-offline", 3);
    assert!(!rec.is_offline());
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, "nv-rpc-fail-next", 4);
    assert!(rec.is_fail_next());
    assert!(has_live_text(host.store(), "FAIL NEXT"));

    // Click Force 500 chip -> sets force_status(Some(500)).
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, "nv-rpc-force-500", 5);
    assert_eq!(rec.force_status(), Some(500));

    // Click Clear button -> empties call log.
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, "nv-rpc-clear", 6);
    assert!(rec.is_empty());
    assert!(has_live_text(host.store(), "Calls: 0"));

    // Headless invoke toggles + invalid arg validation.
    plugin
        .invoke("fail_next", &[("enabled".into(), PluginValue::Bool(false))], &pctx)
        .unwrap();
    plugin
        .invoke("set_offline", &[("offline".into(), PluginValue::Bool(true))], &pctx)
        .unwrap();
    plugin
        .invoke("set_force_status", &[("status".into(), PluginValue::Null)], &pctx)
        .unwrap();
    assert!(!rec.is_fail_next());
    assert!(rec.is_offline());
    assert_eq!(rec.force_status(), None);
    assert!(plugin.invoke("set_force_status", &[("status".into(), PluginValue::Int(999))], &pctx).is_err());
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}

#[test]
fn rpc_recorder_ring_buffer_evicts_oldest() {
    let rec = Arc::new(RpcDevToolsRecorder::with_capacity(2));
    let transport = DevToolsRpcTransport::new(
        MockTransport {
            tags: Vec::new(),
            invalidate_all: false,
        },
        Arc::clone(&rec),
    );
    for n in 1..=4u32 {
        assert_eq!(block_on_ready(call::<Echo>(&transport, &n)).unwrap().value, n);
    }
    let entries = rec.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].id, 3);
    assert_eq!(entries[1].id, 4);
}

#[test]
fn rpc_recorder_ok_and_error_counts_zero_alloc() {
    let rec = Arc::new(RpcDevToolsRecorder::with_capacity(32));
    let transport = DevToolsRpcTransport::new(
        MockTransport {
            tags: Vec::new(),
            invalidate_all: false,
        },
        Arc::clone(&rec),
    );
    for n in 1..=10u32 {
        assert!(block_on_ready(call::<Echo>(&transport, &n)).is_ok());
    }
    rec.set_offline(true);
    for n in 11..=14u32 {
        assert!(block_on_ready(call::<Echo>(&transport, &n)).is_err());
    }

    let (_, probe) = count_allocs(|| std::hint::black_box(vec![1u8; 32]));
    assert!(probe >= 1, "CountingAlloc positive probe failed");

    let ((ok, err), allocs) = count_allocs(|| {
        let mut counts = (0usize, 0usize);
        for _ in 0..64 {
            counts = rec.ok_and_error_counts();
        }
        counts
    });
    assert_eq!((ok, err), (10, 4));
    assert_eq!(
        allocs, 0,
        "RpcDevToolsRecorder::ok_and_error_counts must perform 0 heap allocs (saw {allocs})"
    );
}
