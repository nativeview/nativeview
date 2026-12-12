use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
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
use crate::{ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniformValue, ShaderUniforms, ShaderView};

fn make_shader_store() -> (NodeStore, NodeId, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (preset_node, custom_node, plain_node) = {
        let mut tx = store.tx();
        let preset_node = ShaderView::preset(ShaderPreset::MeshGradient)
            .uniforms(
                ShaderUniforms::new()
                    .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
                    .with_float("uSpeed", 1.5),
            )
            .time_s(2.25)
            .animate(true)
            .create(&mut tx);

        let src = ShaderSource::sksl(
            "half4 main(float2 p) { return half4(1.0, 0.0, 0.0, 1.0); }",
        )
        .with_wgsl(
            "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }",
        );
        let custom_node = ShaderView::custom(src)
            .uniform_int("uSteps", 8)
            .time_s(0.5)
            .create(&mut tx);

        let plain_node = tx.create();
        tx.set_children(NodeId::ROOT, &[preset_node, custom_node, plain_node]);
        tx.commit_into(&mut changes);
        (preset_node, custom_node, plain_node)
    };
    (store, preset_node, custom_node, plain_node)
}

#[test]
fn shader_plugin_inspects_live_nodes_and_handles_headless_actions() {
    let (store, preset_node, _custom_node, _plain_node) = make_shader_store();
    let ctrl = ShaderDevToolsController::new();
    ctrl.record_error(
        Some(preset_node),
        Some(ShaderLanguage::Sksl),
        "undeclared identifier `foo`",
    );
    assert!(ctrl.set_uniform_override(preset_node, "uSpeed", ShaderUniformValue::Float(3.0)));

    let mut plugin = shader_devtools_plugin(Some(ctrl.clone()));
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.shader");
    assert_eq!(meta.title, "Shaders");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(meta.has_node_inspector);
    assert!(meta.actions.iter().any(|a| a.name == "list_shaders"));
    assert!(meta.actions.iter().any(|a| a.name == "set_paused"));
    assert!(meta.actions.iter().any(|a| a.name == "clear_diagnostics"));

    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(preset_node),
        dark_mode: true,
    };

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("shader_count"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("diagnostic_count"), Some(&PluginValue::Int(1)));

    let listed = plugin.invoke("list_shaders", &[], &pctx).expect("list");
    assert_eq!(listed.get("shader_count"), Some(&PluginValue::Int(2)));

    // Pause globally, then resume, then pause single node.
    let paused = plugin
        .invoke("set_paused", &[("paused".into(), PluginValue::Bool(true))], &pctx)
        .expect("pause all");
    assert_eq!(paused.get("all_paused"), Some(&PluginValue::Bool(true)));
    assert!(ctrl.is_all_paused());

    let _ = plugin
        .invoke("set_paused", &[("paused".into(), PluginValue::Bool(false))], &pctx)
        .expect("resume all");
    assert!(!ctrl.is_all_paused());

    let node_pause = plugin
        .invoke(
            "set_paused",
            &[
                ("paused".into(), PluginValue::Bool(true)),
                ("node_id".into(), PluginValue::Int(i64::from(preset_node.raw()))),
            ],
            &pctx,
        )
        .expect("pause node");
    assert_eq!(node_pause.get("paused"), Some(&PluginValue::Bool(true)));
    assert!(ctrl.effective_paused(preset_node, false));

    let cleared = plugin
        .invoke("clear_diagnostics", &[], &pctx)
        .expect("clear diagnostics");
    assert_eq!(cleared.get("diagnostic_count"), Some(&PluginValue::Int(0)));
    assert!(ctrl.diagnostics().is_empty());

    assert!(plugin.invoke("set_paused", &[], &pctx).is_err());
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}

#[test]
fn shader_plugin_surface_view_roundtrip_and_node_inspector_section() {
    let (store, preset_node, custom_node, plain_node) = make_shader_store();
    let ctrl = ShaderDevToolsController::new();
    ctrl.record_warning(Some(custom_node), Some(ShaderLanguage::Wgsl), "fallback active");

    let mut plugin = shader_devtools_plugin(Some(ctrl.clone()));
    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(preset_node),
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
        PluginSurfaceView::new("shader-plugin-host", sig, move |ev| {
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
    assert!(has_text(&host, "mesh-gradient"));
    assert!(has_text(&host, "custom(sksl, wgsl)"));
    assert!(has_text(&host, "uSpeed=1.500"));
    assert!(has_text(&host, "fallback active"));

    // Click "Pause All" chip via mirrored PluginSurfaceView.
    let pause_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-shader-pause-all")
        })
        .expect("nv-shader-pause-all");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), pause_btn, TimestampUs(1), 2.0, 2.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded pause");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("pause delta");
    assert!(ctrl.is_all_paused());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));
    assert!(has_text(&host, "PAUSED"));

    // Click "Clear Diagnostics" and verify log clears in mirrored surface.
    let clear_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-shader-clear-diags")
        })
        .expect("nv-shader-clear-diags");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(2), 2.0, 2.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear");
    let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("clear delta");
    assert!(ctrl.diagnostics().is_empty());
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(3));
    assert!(has_text(&host, "No shader compile diagnostics."));

    // Node-attached inspector section: returns None for non-Shader node.
    assert!(plugin.render_node_section(plain_node, &pctx).is_none());

    // Node-attached inspector section: renders preset, time, flags, and decoded uniforms for Shader node!
    let sec_frame = plugin
        .render_node_section(preset_node, &pctx)
        .expect("shader node inspector section");
    assert!(sec_frame.reset);
    assert!(!sec_frame.nv02_bytes.is_empty());

    let mut sec_host = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(sec_frame));
        PluginSurfaceView::new("shader-sec-host", sig, |_| {}).inline_section()
    });
    sec_host.reconcile(FrameId(1));
    assert!(has_text(&sec_host, "mesh-gradient"));
    assert!(has_text(&sec_host, "2.250s"));
    assert!(has_text(&sec_host, "uColorA"));
    assert!(has_text(&sec_host, "#1c64f2ff"));
    assert!(has_text(&sec_host, "uSpeed"));
    assert!(has_text(&sec_host, "1.500"));
}
