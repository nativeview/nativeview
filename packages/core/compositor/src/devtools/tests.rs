use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{DebugId, Layout, TextContent, Visual};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::{CompositorScene, SceneSyncEnv, SyncCommitParams};

#[test]
fn collector_ring_buffer_caps_at_64_and_extracts_scene_stats() {
    let collector = CompositorDevToolsCollector::new();
    for i in 1..=70u64 {
        collector.record_frame(CompositorStatsSnapshot {
            frame_id: FrameId(i),
            paint_ops: i as u32 * 2,
            damage_rects: 1,
            damage_area_pct: 12.5,
            property_tree_nodes: 10,
            stacking_contexts: 2,
            sdf_batches: 1,
            culled_nodes: 3,
            full_repaint: false,
        });
    }
    let hist = collector.history();
    assert_eq!(hist.len(), COMPOSITOR_HISTORY_CAPACITY);
    assert_eq!(hist.first().unwrap().frame_id, FrameId(7));
    assert_eq!(hist.last().unwrap().frame_id, FrameId(70));
    assert_eq!(collector.latest().unwrap().frame_id, FrameId(70));

    // Verify `from_scene` reads live stats from a real synchronized `CompositorScene`.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[child]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(child)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(37, 99, 235));
        tx.commit_into(&mut changes);
    }
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(viewport);
    layout.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let snap = CompositorStatsSnapshot::from_scene(FrameId(71), &scene, 2, 0);
    assert_eq!(snap.frame_id, FrameId(71));
    assert!(snap.paint_ops >= 1);
    assert!(snap.property_tree_nodes >= 2);
    assert!(snap.stacking_contexts >= 1);
    assert_eq!(snap.sdf_batches, 2);
    assert!(snap.full_repaint);
    assert!((snap.damage_area_pct - 100.0).abs() < 0.01);
}

#[test]
fn compositor_plugin_headless_snapshot_and_actions() {
    let collector = CompositorDevToolsCollector::new();
    collector.record_frame(CompositorStatsSnapshot {
        frame_id: FrameId(1),
        paint_ops: 42,
        damage_rects: 2,
        damage_area_pct: 25.0,
        property_tree_nodes: 18,
        stacking_contexts: 3,
        sdf_batches: 4,
        culled_nodes: 5,
        full_repaint: false,
    });

    let mut plugin = compositor_devtools_plugin(collector.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.compositor");
    assert_eq!(meta.title, "Compositor");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(!meta.has_node_inspector);
    assert!(meta.actions.iter().any(|a| a.name == "set_damage_overlay"));
    assert!(meta.actions.iter().any(|a| a.name == "clear_history"));

    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("frame_count"), Some(&PluginValue::Int(1)));
    let latest = snap.get("latest").expect("latest frame");
    assert_eq!(latest.get("paint_ops"), Some(&PluginValue::Int(42)));

    let res = plugin
        .invoke(
            "set_damage_overlay",
            &[("enabled".into(), PluginValue::Bool(true))],
            &pctx,
        )
        .expect("set_damage_overlay");
    assert_eq!(res.get("show_damage_rects"), Some(&PluginValue::Bool(true)));
    assert!(collector.show_damage_rects());

    let _ = plugin
        .invoke(
            "set_wireframe",
            &[("enabled".into(), PluginValue::Bool(true))],
            &pctx,
        )
        .expect("set_wireframe");
    assert!(collector.debug_flags().wireframe);

    assert!(plugin.invoke("set_damage_overlay", &[], &pctx).is_err());
    assert!(plugin.invoke("nope", &[], &pctx).is_err());

    let cleared = plugin.invoke("clear_history", &[], &pctx).expect("clear");
    assert_eq!(cleared.get("frame_count"), Some(&PluginValue::Int(0)));
    assert!(collector.history().is_empty());
}

#[test]
fn compositor_plugin_surface_view_roundtrip_and_button_clicks() {
    let collector = CompositorDevToolsCollector::new();
    collector.record_frame(CompositorStatsSnapshot {
        frame_id: FrameId(9),
        paint_ops: 88,
        damage_rects: 2,
        damage_area_pct: 37.5,
        property_tree_nodes: 20,
        stacking_contexts: 4,
        sdf_batches: 3,
        culled_nodes: 6,
        full_repaint: false,
    });

    let mut plugin = compositor_devtools_plugin(collector.clone());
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
    let slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        slot_init.set(Some(sig));
        PluginSurfaceView::new("comp-plugin-host", sig, move |ev| {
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
    assert!(has_text(&host, "Frame #9"));
    assert!(has_text(&host, "37.5%"));

    // Click the "Damage Overlay" chip via mirrored PluginSurfaceView!
    let dmg_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-damage-overlay")
        })
        .expect("nv-comp-damage-overlay chip");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), dmg_btn, TimestampUs(1), 2.0, 2.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded press");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta frame");
    assert!(collector.show_damage_rects());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));
    assert!(has_text(&host, "damage=true"));

    // Click "Clear History" and verify UI transitions to empty state!
    let clear_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-clear-history")
        })
        .expect("nv-comp-clear-history button");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(2), 2.0, 2.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear");
    let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("clear delta");
    assert!(collector.history().is_empty());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(3));
    assert!(has_text(&host, "No compositor frames recorded yet."));
}
