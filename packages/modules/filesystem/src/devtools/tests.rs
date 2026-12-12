use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::MemoryFilesystem;

fn store_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<nativeview_abi::NodeId> {
    store
        .live_nodes()
        .find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
}

#[test]
fn ring_buffer_bounds_and_stats_tracking() {
    let rec = FilesystemDevToolsRecorder::with_capacity(2);
    rec.record_read("/a.txt", 100, 12);
    rec.record_write("/b.txt", 250, 30);
    rec.record_error(FilesystemOpKind::Remove, "/c.txt", 5, "permission denied");

    let entries = rec.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "/b.txt");
    assert_eq!(entries[1].path, "/c.txt");
    assert_eq!(entries[1].error.as_deref(), Some("permission denied"));

    let stats = rec.stats();
    assert_eq!(stats.total_ops, 3);
    assert_eq!(stats.error_count, 1);
    assert_eq!(stats.total_bytes, 350);
    assert_eq!(stats.retained_ops, 2);
    assert_eq!(stats.capacity, 2);
}

#[test]
fn headless_snapshot_and_sandboxed_list_dir_stat_and_clear_log() {
    let dir = std::env::temp_dir().join(format!("nv_fs_devtools_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("hello.txt"), b"hello world").unwrap();

    let rec = FilesystemDevToolsRecorder::new();
    rec.add_sandbox_root("sandbox", dir.display().to_string());
    rec.record_mkdir(dir.join("sub").display().to_string(), 14);

    let mut plugin = filesystem_devtools_plugin(rec.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.filesystem");
    assert_eq!(meta.title, "Filesystem");
    assert_eq!(meta.category, "os");
    assert!(meta.has_ui);
    assert!(!meta.has_node_inspector);

    let store = NodeStore::new();
    let ctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    // list_dir with no path lists configured sandbox roots.
    let roots_res = plugin.invoke("list_dir", &[], &ctx).expect("list roots");
    assert_eq!(roots_res.get("count"), Some(&PluginValue::Int(1)));

    // list_dir by sandbox root name.
    let list_res = plugin
        .invoke("list_dir", &[("path".into(), PluginValue::str("sandbox"))], &ctx)
        .expect("list sandbox");
    assert_eq!(list_res.get("count"), Some(&PluginValue::Int(2)));

    // stat inside sandbox root.
    let stat_res = plugin
        .invoke(
            "stat",
            &[("path".into(), PluginValue::str("sandbox/hello.txt"))],
            &ctx,
        )
        .expect("stat hello.txt");
    assert_eq!(stat_res.get("is_file"), Some(&PluginValue::Bool(true)));
    assert_eq!(stat_res.get("size"), Some(&PluginValue::Int(11)));

    // Traversal outside sandbox is rejected and logged as an error.
    let escape = plugin.invoke(
        "stat",
        &[("path".into(), PluginValue::str("sandbox/../../etc/passwd"))],
        &ctx,
    );
    assert!(escape.is_err());

    let snap = plugin.snapshot(&ctx);
    assert_eq!(
        snap.get("stats").and_then(|s| s.get("error_count")),
        Some(&PluginValue::Int(1))
    );

    // clear_log resets entries & stats while keeping roots.
    let cleared = plugin.invoke("clear_log", &[], &ctx).expect("clear_log");
    assert_eq!(cleared.get("cleared"), Some(&PluginValue::Bool(true)));
    assert!(rec.entries().is_empty());
    assert_eq!(rec.sandbox_roots().len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn surface_roundtrip_filter_toggle_and_clear_log_button() {
    let mem = MemoryFilesystem::new();
    let rec = FilesystemDevToolsRecorder::new().with_backend_roots(&mem);
    rec.record_read("/mem/data/app.db", 2048, 85);
    rec.record_error(FilesystemOpKind::Write, "/mem/cache/out.tmp", 12, "disk full");

    let mut plugin = filesystem_devtools_plugin(rec.clone());
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);
    assert!(!frame0.nv02_bytes.is_empty());

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("fs-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let texts = store_texts(host.store());
    assert!(texts.iter().any(|t| t == "/mem/data/app.db"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "/mem/cache/out.tmp"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "/mem/documents"), "sandbox roots must appear: {texts:?}");

    // Click "Errors Only" filter chip -> only error entry remains visible.
    let err_chip = find_by_test_id(host.store(), "fs-filter-errors").expect("errors filter chip");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), err_chip, TimestampUs(10), 4.0, 4.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded filter event");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("filter delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));

    let filtered_texts = store_texts(host.store());
    assert!(
        !filtered_texts.iter().any(|t| t == "/mem/data/app.db"),
        "non-error read must be hidden under Errors Only: {filtered_texts:?}"
    );
    assert!(
        filtered_texts.iter().any(|t| t == "/mem/cache/out.tmp"),
        "failed write must remain visible: {filtered_texts:?}"
    );

    // Click "Clear Log" button -> clears recorder and shows empty state.
    let clear_btn = find_by_test_id(host.store(), "fs-clear-log").expect("clear log btn");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(20), 4.0, 4.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear event");
    let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("clear delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(3));

    assert!(rec.entries().is_empty());
    let after_clear = store_texts(host.store());
    assert!(
        after_clear.iter().any(|t| t == "No failed filesystem operations."),
        "empty state expected after clear: {after_clear:?}"
    );
}
