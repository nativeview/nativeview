use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::{encode_rgba_png, Image, ImageCache, ImageSrc};

fn make_image_store() -> (NodeStore, NodeId, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (url_node, inline_node, plain_node) = {
        let mut tx = store.tx();
        let url_node = tx.create();
        let inline_node = tx.create();
        let plain_node = tx.create();
        tx.set_children(NodeId::ROOT, &[url_node, inline_node, plain_node]);

        let url_src = ImageSrc::from("https://cdn.example.com/hero.png");
        tx.edit::<Image>(url_node)
            .src(Some(&url_src))
            .alt("Hero banner")
            .fit(ImageFit::Cover)
            .sampling(ImageSampling::High)
            .tint(Some(Rgba::new(0xFF, 0x88, 0x00, 0xFF)))
            .intrinsic_width(Some(256))
            .intrinsic_height(Some(128));

        let rgba = [10u8, 20, 30, 255].repeat(4);
        let png = encode_rgba_png(2, 2, &rgba).expect("png");
        let inline_src = ImageSrc::EncodedBytes(Arc::from(png));
        tx.edit::<Image>(inline_node)
            .src(Some(&inline_src))
            .fit(ImageFit::Contain)
            .sampling(ImageSampling::Nearest)
            .intrinsic_width(Some(2))
            .intrinsic_height(Some(2));

        tx.commit_into(&mut changes);
        (url_node, inline_node, plain_node)
    };
    (store, url_node, inline_node, plain_node)
}

#[test]
fn image_plugin_inspects_nodes_cache_telemetry_and_actions() {
    let (store, url_node, _inline_node, _plain_node) = make_image_store();
    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    let rgba = [200u8, 100, 50, 255].repeat(16);
    let png = encode_rgba_png(4, 4, &rgba).expect("png");
    let _key = cache.register_png_bytes(&png).expect("register");

    let rec = ImageDevToolsRecorder::with_cache(Arc::clone(&cache));
    rec.record_cache_hit();
    rec.record_cache_hit();
    rec.record_cache_miss();
    rec.record_decode(4, 4, 64);
    rec.record_failure(Some(url_node), "https://broken.test/404.png", "HTTP 404");

    let mut plugin = image_devtools_plugin(Some(rec.clone()));
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.image");
    assert_eq!(meta.title, "Images");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(meta.has_node_inspector);
    assert!(meta.actions.iter().any(|a| a.name == "clear_log"));

    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(url_node),
        dark_mode: true,
    };

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("image_count"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("url_count"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("resource_count"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("cache_hits"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("cache_misses"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("resident_entries"), Some(&PluginValue::Int(1)));
    assert!(snap.get("memory_estimate_kib").and_then(PluginValue::as_f64).unwrap_or(0.0) > 0.0);

    let cleared = plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
    assert_eq!(cleared.get("failed_count"), Some(&PluginValue::Int(0)));
    assert!(rec.snapshot().failed_loads.is_empty());
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}

#[test]
fn image_plugin_surface_view_roundtrip_and_node_inspector_section() {
    let (store, url_node, _inline_node, plain_node) = make_image_store();
    let rec = ImageDevToolsRecorder::new();
    rec.record_cache_hit();
    rec.record_failure(Some(url_node), "https://broken.test/missing.png", "decode error");

    let mut plugin = image_devtools_plugin(Some(rec.clone()));
    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(url_node),
        dark_mode: true,
    };

    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);
    assert!(!frame0.nv02_bytes.is_empty());

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        slot_init.set(Some(sig));
        PluginSurfaceView::new("image-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let has_text = |surface: &ReactiveSurface, needle: &str| {
        surface.store().live_nodes().any(|id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text().contains(needle))
        })
    };
    assert!(has_text(&host, "https://cdn.example.com/hero.png"));
    assert!(has_text(&host, "256x128"));
    assert!(has_text(&host, "https://broken.test/missing.png"));

    // Click "Clear Log" button in mirrored PluginSurfaceView.
    let clear_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-image-clear-log")
        })
        .expect("nv-image-clear-log");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(1), 2.0, 2.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded clear");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("clear delta");
    assert!(rec.snapshot().failed_loads.is_empty());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));
    assert!(has_text(&host, "No failed image loads."));

    // Node-attached inspector section: returns None for non-Image node.
    assert!(plugin.render_node_section(plain_node, &pctx).is_none());

    // Node-attached inspector section: renders URL, dimensions, fit, sampling, alt, tint for Image node.
    let sec_frame = plugin
        .render_node_section(url_node, &pctx)
        .expect("image node inspector section");
    assert!(sec_frame.reset);
    assert!(!sec_frame.nv02_bytes.is_empty());

    let mut sec_host = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(sec_frame));
        PluginSurfaceView::new("image-sec-host", sig, |_| {}).inline_section()
    });
    sec_host.reconcile(FrameId(1));
    assert!(has_text(&sec_host, "https://cdn.example.com/hero.png"));
    assert!(has_text(&sec_host, "256x128"));
    assert!(has_text(&sec_host, "Cover"));
    assert!(has_text(&sec_host, "Hero banner"));
    assert!(has_text(&sec_host, "#ff8800ff"));
}
