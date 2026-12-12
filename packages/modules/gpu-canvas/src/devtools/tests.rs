use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::{Camera2D, CircleInstance, ColorRgba32, GpuScene2D, GpuSurface, PrimitiveId};

fn make_gpu_surface_store() -> (NodeStore, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (gpu_node, plain_node) = {
        let mut tx = store.tx();
        let gpu_node = tx.create();
        let plain_node = tx.create();
        tx.set_children(NodeId::ROOT, &[gpu_node, plain_node]);
        tx.edit::<GpuSurface>(gpu_node).surface_id(7).frame_rev(12);
        tx.commit_into(&mut changes);
        (gpu_node, plain_node)
    };
    (store, gpu_node, plain_node)
}

#[test]
fn gpu_canvas_plugin_records_scene_passes_and_handles_headless_actions() {
    let (store, gpu_node, _plain_node) = make_gpu_surface_store();
    let rec = GpuCanvasDevToolsRecorder::new();

    let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
    scene.push_circle(CircleInstance::new(
        PrimitiveId(1),
        [0.0, 0.0],
        16.0,
        ColorRgba32::WHITE,
        ColorRgba32::WHITE,
        1.0,
    ));
    rec.record_scene_snapshot(7, 11, &scene);
    rec.record_pass(GpuCanvasPassEvent {
        surface_id: 7,
        frame_rev: 12,
        draw_calls: 3,
        vertices: 420,
        instances: 70,
        render_passes: 2,
        pass_time_us: 350,
        label: "wgpu-sdf".to_owned(),
    });

    let mut plugin = gpu_canvas_devtools_plugin(Some(rec.clone()));
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.gpu_canvas");
    assert_eq!(meta.title, "GPU Canvas");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(meta.has_node_inspector);
    assert!(meta.actions.iter().any(|a| a.name == "clear_log"));

    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(gpu_node),
        dark_mode: true,
    };

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("node_count"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("surface_count"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("total_frames"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("total_draw_calls"), Some(&PluginValue::Int(4)));
    assert_eq!(snap.get("total_vertices"), Some(&PluginValue::Int(426)));
    assert_eq!(snap.get("total_passes"), Some(&PluginValue::Int(3)));

    let cleared = plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
    assert_eq!(cleared.get("total_passes"), Some(&PluginValue::Int(0)));
    assert_eq!(rec.snapshot().total_frames, 0);
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}

#[test]
fn gpu_canvas_plugin_surface_view_roundtrip_and_node_inspector_section() {
    let (store, gpu_node, plain_node) = make_gpu_surface_store();
    let rec = GpuCanvasDevToolsRecorder::new();
    rec.record_pass(GpuCanvasPassEvent {
        surface_id: 7,
        frame_rev: 12,
        draw_calls: 4,
        vertices: 960,
        instances: 160,
        render_passes: 1,
        pass_time_us: 180,
        label: "wgpu-sdf".to_owned(),
    });

    let mut plugin = gpu_canvas_devtools_plugin(Some(rec.clone()));
    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(gpu_node),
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
        PluginSurfaceView::new("gpu-canvas-plugin-host", sig, move |ev| {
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
    assert!(has_text(&host, "surface_id=7"));
    assert!(has_text(&host, "960 verts"));
    assert!(has_text(&host, "wgpu-sdf"));

    // Node-attached inspector section: returns None for non-GpuSurface node.
    assert!(plugin.render_node_section(plain_node, &pctx).is_none());

    // Node-attached inspector section: renders surface_id, frame_rev, and telemetry for GpuSurface node.
    let sec_frame = plugin
        .render_node_section(gpu_node, &pctx)
        .expect("gpu_surface node inspector section");
    assert!(sec_frame.reset);
    assert!(!sec_frame.nv02_bytes.is_empty());

    let mut sec_host = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(sec_frame));
        PluginSurfaceView::new("gpu-sec-host", sig, |_| {}).inline_section()
    });
    sec_host.reconcile(FrameId(1));
    assert!(has_text(&sec_host, "180 us"));
    assert!(has_text(&sec_host, "960"));

    // Click "Clear Log" button via mirrored PluginSurfaceView and verify UI updates!
    let clear_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-gpu-canvas-clear-log")
        })
        .expect("nv-gpu-canvas-clear-log");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(1), 2.0, 2.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded clear");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("clear delta");
    assert_eq!(rec.snapshot().total_frames, 0);
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));
    assert!(has_text(&host, "No GPU Canvas passes recorded yet."));
}
