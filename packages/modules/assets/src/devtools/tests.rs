use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_resources::AssetSource;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::BundleAssetSource;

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
fn instrumented_bundle_source_and_headless_actions() {
    let dir = std::env::temp_dir().join(format!("nv_assets_devtools_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    std::fs::write(dir.join("icons/logo.png"), b"\x89PNGdemo1234").unwrap();

    let bundle = BundleAssetSource::from_dir(&dir);
    let rec = AssetsDevToolsRecorder::new().with_bundle_source(&bundle);
    let source = InstrumentedAssetSource::new(bundle, rec.clone());

    let ok = source.load("asset://icons/logo.png").unwrap().unwrap();
    assert_eq!(ok.bytes.len(), 12);
    // Record a subsequent cache hit for the same asset.
    rec.record_load(AssetLoadSample {
        id: "asset://icons/logo.png".into(),
        kind: AssetKind::Image,
        byte_size: 12,
        cache_hit: true,
        duration_us: 4,
        source_name: "memory-cache".into(),
        media_type: Some("image/png".into()),
    });
    // Trigger a missing-file error through the instrumented source.
    assert!(source.load("asset://icons/missing.png").unwrap().is_err());

    let mut plugin = assets_devtools_plugin(rec.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.assets");
    assert_eq!(meta.title, "Assets");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(!meta.has_node_inspector);

    let store = NodeStore::new();
    let ctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let listed = plugin.invoke("list_assets", &[], &ctx).expect("list_assets");
    assert_eq!(listed.get("count"), Some(&PluginValue::Int(2)));

    let snap = plugin.snapshot(&ctx);
    let stats = snap.get("stats").expect("stats");
    assert_eq!(stats.get("registered_count"), Some(&PluginValue::Int(2)));
    assert_eq!(stats.get("total_bytes"), Some(&PluginValue::Int(12)));
    assert_eq!(stats.get("cache_hits"), Some(&PluginValue::Int(1)));
    assert_eq!(stats.get("cache_misses"), Some(&PluginValue::Int(2)));
    assert_eq!(stats.get("error_count"), Some(&PluginValue::Int(1)));

    let cleared = plugin.invoke("clear_log", &[], &ctx).expect("clear_log");
    assert_eq!(cleared.get("cleared"), Some(&PluginValue::Bool(true)));
    assert!(rec.log().is_empty());
    assert_eq!(rec.stats().error_count, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn surface_roundtrip_filter_errors_and_clear_log_button() {
    let rec = AssetsDevToolsRecorder::new();
    rec.record_load(AssetLoadSample {
        id: "asset://fonts/inter.ttf".into(),
        kind: AssetKind::Font,
        byte_size: 4096,
        cache_hit: true,
        duration_us: 22,
        source_name: "bundle-font".into(),
        media_type: Some("font/ttf".into()),
    });
    rec.record_error(
        "asset://images/hero.webp",
        AssetKind::Image,
        15,
        "bundle",
        "asset not found",
    );

    let mut plugin = assets_devtools_plugin(rec.clone());
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("assets-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let texts = store_texts(host.store());
    assert!(texts.iter().any(|t| t == "asset://fonts/inter.ttf"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "asset://images/hero.webp"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "HIT"), "HIT badge expected: {texts:?}");
    assert!(texts.iter().any(|t| t == "ERR"), "ERR badge expected: {texts:?}");

    // Filter to errors only.
    let err_btn = find_by_test_id(host.store(), "assets-filter-errors").expect("errors filter");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), err_btn, TimestampUs(10), 4.0, 4.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded filter event");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("filter delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));

    let filtered = store_texts(host.store());
    assert!(
        !filtered.iter().any(|t| t == "asset://fonts/inter.ttf"),
        "healthy font must be hidden under Errors Only: {filtered:?}"
    );
    assert!(
        filtered.iter().any(|t| t == "asset://images/hero.webp"),
        "failed asset must remain visible: {filtered:?}"
    );

    // Click Clear Log.
    let clear_btn = find_by_test_id(host.store(), "assets-clear-log").expect("clear btn");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(20), 4.0, 4.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear event");
    let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("clear delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(3));

    assert!(rec.log().is_empty());
    let after_clear = store_texts(host.store());
    assert!(
        after_clear
            .iter()
            .any(|t| t == "No failed asset loads recorded."),
        "empty state expected after clear: {after_clear:?}"
    );
}
