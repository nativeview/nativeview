//! Interactive `view!` + `NV02` [`DevToolsPlugin`] and `Elements` node inspector for `nv.gpu_canvas`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, NodeId};
use nativeview_engine::devtools::{
    DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginSurfaceFrame,
    PluginUiEvent, PluginValue,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::{
    inspect_gpu_surface_node, inspect_gpu_surface_nodes, GpuCanvasDevToolsRecorder,
    GpuCanvasPassEvent, GpuCanvasSurfaceStats, GpuCanvasTelemetrySnapshot, GpuSurfaceNodeInfo,
    GPU_CANVAS_LOG_CAPACITY, GPU_CANVAS_PLUGIN_ID,
};

#[derive(Default)]
struct GpuCanvasInspectCache {
    nodes: Vec<GpuSurfaceNodeInfo>,
    inspected_node: Option<GpuSurfaceNodeInfo>,
}

fn gpu_canvas_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: GPU_CANVAS_PLUGIN_ID.to_owned(),
        title: "GPU Canvas".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![PluginActionDesc {
            name: "clear_log".to_owned(),
            description: "Clear recorded GPU Canvas pass telemetry and counters.".to_owned(),
            params: vec![],
        }],
    }
}

/// Runtime [`DevToolsPlugin`] inspecting live [`crate::GpuSurface`] nodes and draw-call,
/// vertex, instance, and render-pass telemetry from [`GpuCanvasDevToolsRecorder`].
pub struct GpuCanvasDevToolsPlugin {
    inner: ViewDevToolsPlugin,
    cache: Rc<RefCell<GpuCanvasInspectCache>>,
    recorder: GpuCanvasDevToolsRecorder,
}

impl GpuCanvasDevToolsPlugin {
    fn sync_store(&self, ctx: &PluginInspectContext<'_>) {
        self.cache.borrow_mut().nodes = inspect_gpu_surface_nodes(ctx.store);
    }

    fn build_snapshot(&self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        let nodes = inspect_gpu_surface_nodes(ctx.store);
        let tel = self.recorder.snapshot();
        PluginValue::map([
            ("node_count", PluginValue::Int(nodes.len() as i64)),
            ("surface_count", PluginValue::Int(tel.surfaces.len() as i64)),
            ("total_frames", PluginValue::Int(tel.total_frames as i64)),
            (
                "total_draw_calls",
                PluginValue::Int(tel.total_draw_calls as i64),
            ),
            ("total_vertices", PluginValue::Int(tel.total_vertices as i64)),
            (
                "total_instances",
                PluginValue::Int(tel.total_instances as i64),
            ),
            ("total_passes", PluginValue::Int(tel.total_passes as i64)),
            (
                "nodes",
                PluginValue::list(nodes.iter().map(|n| {
                    let stats = tel
                        .surfaces
                        .iter()
                        .find(|s| s.surface_id == n.surface_id)
                        .copied();
                    n.to_plugin_value(stats)
                })),
            ),
            (
                "surfaces",
                PluginValue::list(
                    tel.surfaces
                        .iter()
                        .copied()
                        .map(GpuCanvasSurfaceStats::to_plugin_value),
                ),
            ),
            (
                "recent_passes",
                PluginValue::list(
                    tel.recent_passes
                        .iter()
                        .map(GpuCanvasPassEvent::to_plugin_value),
                ),
            ),
        ])
    }
}

/// Creates a ready-to-register `nv.gpu_canvas` [`GpuCanvasDevToolsPlugin`].
#[must_use]
pub fn gpu_canvas_devtools_plugin(
    recorder: Option<GpuCanvasDevToolsRecorder>,
) -> GpuCanvasDevToolsPlugin {
    let recorder = recorder.unwrap_or_default();
    let cache = Rc::new(RefCell::new(GpuCanvasInspectCache::default()));

    let ui_cache = Rc::clone(&cache);
    let ui_rec = recorder.clone();
    let sec_cache = Rc::clone(&cache);
    let sec_rec = recorder.clone();

    let inner = ViewDevToolsPlugin::new(gpu_canvas_meta(), move |ctx| {
        let local_rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();

        let rec_clear = ui_rec.clone();
        let rec_body = ui_rec.clone();
        let cache_body = Rc::clone(&ui_cache);

        let toolbar = dt_toolbar(
            pal,
            vec![dt_button(
                "nv-gpu-canvas-clear-log",
                "Clear Log",
                pal,
                move || {
                    rec_clear.clear_log();
                    local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            )],
        )
        .into_any_view();

        let body = Match::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = local_rev.get();
                let nodes = cache_body.borrow().nodes.clone();
                let tel = rec_body.snapshot();
                (nodes, tel)
            },
            move |(nodes, tel): &(Vec<GpuSurfaceNodeInfo>, GpuCanvasTelemetrySnapshot)| {
                render_gpu_canvas_tab(nodes, tel, pal)
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_node_section(move |_node_id, ctx| {
        let info = sec_cache.borrow().inspected_node?;
        let stats = sec_rec.surface_stats(info.surface_id.0);
        let pal = move || ctx.palette();
        Some(render_gpu_surface_node_section(info, stats, pal))
    });

    GpuCanvasDevToolsPlugin {
        inner,
        cache,
        recorder,
    }
}

impl DevToolsPlugin for GpuCanvasDevToolsPlugin {
    fn meta(&self) -> DevToolsPluginMeta {
        self.inner.meta()
    }

    fn snapshot(&mut self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        self.sync_store(ctx);
        self.build_snapshot(ctx)
    }

    fn invoke(
        &mut self,
        action: &str,
        _args: &[(String, PluginValue)],
        ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        self.sync_store(ctx);
        match action {
            "clear_log" => {
                self.recorder.clear_log();
                Ok(PluginValue::map([
                    ("cleared", PluginValue::Bool(true)),
                    ("total_passes", PluginValue::Int(0)),
                ]))
            }
            other => Err(format!(
                "unknown action `{other}` on plugin `{GPU_CANVAS_PLUGIN_ID}`"
            )),
        }
    }

    fn mount_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.sync_store(ctx);
        self.inner.mount_ui(ctx)
    }

    fn poll_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.sync_store(ctx);
        self.inner.poll_ui(ctx)
    }

    fn dispatch_ui_event(
        &mut self,
        event: &PluginUiEvent,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        self.sync_store(ctx);
        self.inner.dispatch_ui_event(event, ctx)
    }

    fn render_node_section(
        &mut self,
        node_id: NodeId,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        self.cache.borrow_mut().inspected_node = inspect_gpu_surface_node(ctx.store, node_id);
        self.inner.render_node_section(node_id, ctx)
    }
}

fn render_gpu_canvas_tab(
    nodes: &[GpuSurfaceNodeInfo],
    tel: &GpuCanvasTelemetrySnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let summary = dt_section(
        "GPU Canvas Summary",
        pal,
        vec![
            dt_kv("Live GpuSurface Nodes", nodes.len().to_string(), pal),
            dt_kv("Tracked Surfaces", tel.surfaces.len().to_string(), pal),
            dt_kv("Total Frames", tel.total_frames.to_string(), pal),
            dt_kv("Total Draw Calls", tel.total_draw_calls.to_string(), pal),
            dt_kv("Total Vertices", tel.total_vertices.to_string(), pal),
            dt_kv("Total Render Passes", tel.total_passes.to_string(), pal),
        ],
    )
    .into_any_view();

    let node_rows: Vec<AnyView> = if nodes.is_empty() {
        vec![dt_empty(
            "No live GpuSurface nodes in the inspected surface.",
            pal,
        )]
    } else {
        nodes
            .iter()
            .map(|n| {
                let stats = tel.surfaces.iter().find(|s| s.surface_id == n.surface_id);
                let detail = match stats {
                    Some(s) => format!(
                        "{} draws · {} verts · {} passes ({} us)",
                        s.draw_calls, s.vertices, s.render_passes, s.pass_time_us
                    ),
                    None => "no pass telemetry yet".to_owned(),
                };
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_col()
                            .gap(2.0)
                            .padding_xy(4.0, 4.0)
                            .border_radius(4.0)
                            .bg(p.bg_elevated),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(6.0),
                            )
                            .child(Text(format!(
                                "#{} · surface_id={}",
                                n.node_id.raw(), n.surface_id
                            )))
                            .child(dt_badge(
                                format!("rev {}", n.frame_rev),
                                p.tag,
                                p.bg_subtle,
                            )),
                    )
                    .child(Text(detail))
                    .into_any_view()
            })
            .collect()
    };

    let surfaces_section = dt_section(
        format!("Live Surfaces ({})", nodes.len()),
        pal,
        node_rows,
    )
    .into_any_view();

    let pass_rows: Vec<AnyView> = if tel.recent_passes.is_empty() {
        vec![dt_empty("No GPU Canvas passes recorded yet.", pal)]
    } else {
        tel.recent_passes
            .iter()
            .rev()
            .map(|ev| {
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(6.0)
                            .padding_xy(4.0, 2.0),
                    )
                    .child(Text(format!(
                        "s{} rev {} · {} draws · {} verts · {} inst",
                        ev.surface_id, ev.frame_rev, ev.draw_calls, ev.vertices, ev.instances
                    )))
                    .child(dt_badge(ev.label.clone(), p.success, p.success_bg))
                    .into_any_view()
            })
            .collect()
    };

    let passes_section = dt_section(
        format!(
            "Recent Passes ({}/{GPU_CANVAS_LOG_CAPACITY})",
            tel.recent_passes.len()
        ),
        pal,
        pass_rows,
    )
    .into_any_view();

    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0).width_pct(100.0))
        .child(summary)
        .child(surfaces_section)
        .child(passes_section)
        .into_any_view()
}

fn render_gpu_surface_node_section(
    info: GpuSurfaceNodeInfo,
    stats: Option<GpuCanvasSurfaceStats>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let mut rows: Vec<AnyView> = vec![
        dt_kv("Surface ID", info.surface_id.to_string(), pal),
        dt_kv("Frame Revision", info.frame_rev.to_string(), pal),
    ];
    if let Some(s) = stats {
        rows.push(dt_kv("Draw Calls", s.draw_calls.to_string(), pal));
        rows.push(dt_kv("Vertices", s.vertices.to_string(), pal));
        rows.push(dt_kv("Instances", s.instances.to_string(), pal));
        rows.push(dt_kv("Render Passes", s.render_passes.to_string(), pal));
        rows.push(dt_kv("Pass Time", format!("{} us", s.pass_time_us), pal));
    } else {
        rows.push(dt_empty("No pass telemetry recorded for this surface.", pal));
    }
    dt_section("GPU Canvas", pal, rows).into_any_view()
}
