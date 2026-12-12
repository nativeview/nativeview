#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::{
    console_devtools_plugin, devtools_console, ConsoleLogLevel, DevToolsConsoleLog,
    PluginSurfaceView,
};
use nativeview_view::ReactiveSurface;

fn collect_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

#[test]
fn console_ring_buffer_bounds_and_counts() {
    let log = DevToolsConsoleLog::with_capacity(3);
    let s1 = log.trace("sys", "boot");
    let s2 = log.debug("net", "connect");
    let s3 = log.info("app", "ready");
    let s4 = log.warn("ui", "slow frame");
    let s5 = log.error("io", "disk full");
    assert_eq!((s1, s2, s3, s4, s5), (1, 2, 3, 4, 5));
    assert_eq!(log.len(), 3);
    let entries = log.entries();
    assert_eq!(entries[0].seq, 3);
    assert_eq!(entries[2].seq, 5);
    let counts = log.counts();
    assert_eq!(counts.info, 1);
    assert_eq!(counts.warn, 1);
    assert_eq!(counts.error, 1);
    assert_eq!(counts.total(), 3);
}

#[test]
fn console_plugin_headless_snapshot_invoke_and_errors() {
    let log = DevToolsConsoleLog::shared();
    let mut plugin = console_devtools_plugin(Arc::clone(&log));
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.console");
    assert_eq!(meta.title, "Console");
    assert_eq!(meta.category, "diagnostics");
    assert!(meta.has_ui);
    assert!(!meta.has_node_inspector);
    assert_eq!(meta.actions.len(), 3);

    let store = NodeStore::new();
    let ctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    // Validation errors on invalid action / args
    assert!(plugin.invoke("unknown", &[], &ctx).is_err());
    assert!(plugin
        .invoke(
            "log",
            &[
                ("level".into(), PluginValue::str("bogus")),
                ("message".into(), PluginValue::str("x")),
            ],
            &ctx,
        )
        .is_err());
    assert!(plugin
        .invoke(
            "log",
            &[
                ("level".into(), PluginValue::str("info")),
                ("message".into(), PluginValue::str("bad node")),
                ("node_id".into(), PluginValue::Int(-1)),
            ],
            &ctx,
        )
        .is_err());

    let res = plugin
        .invoke(
            "log",
            &[
                ("level".into(), PluginValue::str("info")),
                ("target".into(), PluginValue::str("router")),
                ("message".into(), PluginValue::str("navigated to /home")),
                ("node_id".into(), PluginValue::Int(42)),
            ],
            &ctx,
        )
        .expect("log info");
    assert_eq!(res.get("seq").and_then(PluginValue::as_i64), Some(1));

    plugin
        .invoke(
            "log",
            &[
                ("level".into(), PluginValue::str("error")),
                ("message".into(), PluginValue::str("request failed")),
            ],
            &ctx,
        )
        .expect("log error");

    let filt = plugin
        .invoke(
            "filter",
            &[("min_level".into(), PluginValue::str("warn"))],
            &ctx,
        )
        .expect("filter warn");
    assert_eq!(filt.get("matching").and_then(PluginValue::as_i64), Some(1));

    let snap = plugin.snapshot(&ctx);
    assert_eq!(snap.get("total").and_then(PluginValue::as_i64), Some(2));
    assert_eq!(
        snap.get("min_level").and_then(PluginValue::as_str),
        Some("warn")
    );
    let PluginValue::List(entries) = snap.get("entries").unwrap() else {
        panic!("expected entries list");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].get("message").and_then(PluginValue::as_str),
        Some("request failed")
    );

    plugin.invoke("clear", &[], &ctx).expect("clear");
    assert!(log.is_empty());
}

#[test]
fn console_plugin_surface_view_roundtrip_filter_clear_and_theme_poll() {
    let log = DevToolsConsoleLog::shared();
    log.info("router", "mounted /dashboard");
    log.log(ConsoleLogLevel::Error, "net", "500 Internal Error", Some(7));

    let mut plugin = console_devtools_plugin(Arc::clone(&log));
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("console-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let texts = collect_texts(host.store());
    assert!(texts.iter().any(|t| t == "mounted /dashboard"));
    assert!(texts.iter().any(|t| t == "500 Internal Error"));
    assert!(texts.iter().any(|t| t == "#7"));

    // Click "Errors" filter chip via mirrored PluginSurfaceView.
    let err_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "console-filter-error")
        })
        .expect("console-filter-error button");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), err_btn, TimestampUs(1), 5.0, 5.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded filter event");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));

    let texts_err = collect_texts(host.store());
    assert!(!texts_err.iter().any(|t| t == "mounted /dashboard"));
    assert!(texts_err.iter().any(|t| t == "500 Internal Error"));

    // Poll with light theme after logging a new error externally.
    log.error("gpu", "shader link error");
    let light_ctx = PluginInspectContext {
        dark_mode: false,
        ..pctx
    };
    let poll_delta = plugin.poll_ui(&light_ctx).expect("poll_ui delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(poll_delta)));
    host.reconcile(FrameId(3));
    let texts_polled = collect_texts(host.store());
    assert!(texts_polled.iter().any(|t| t == "shader link error"));

    // Click "Clear" button via mirrored PluginSurfaceView.
    let clear_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "console-clear")
        })
        .expect("console-clear button");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(2), 5.0, 5.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear event");
    let delta2 = plugin.dispatch_ui_event(&ev2, &light_ctx).expect("delta2");
    assert!(log.is_empty());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(4));

    let texts_empty = collect_texts(host.store());
    assert!(texts_empty.iter().any(|t| t.contains("No console entries")));
}

#[test]
fn global_devtools_console_is_shared() {
    let c = devtools_console();
    let before = c.version();
    let _ = c.info("test", "global console smoke");
    assert!(c.version() > before);
}
