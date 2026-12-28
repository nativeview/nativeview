//! Interactive `view!` + `NV02` [`DevToolsPlugin`] and `Elements` node inspector for `nv.image`.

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
    inspect_image_node, inspect_image_nodes, ImageDevToolsRecorder, ImageLoadFailure,
    ImageNodeInfo, ImageTelemetrySnapshot, IMAGE_PLUGIN_ID,
};

#[derive(Default)]
struct ImageInspectCache {
    nodes: Vec<ImageNodeInfo>,
    inspected_node: Option<ImageNodeInfo>,
}

fn image_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: IMAGE_PLUGIN_ID.to_owned(),
        title: "Images".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![PluginActionDesc {
            name: "clear_log".to_owned(),
            description: "Clear recorded failed image load diagnostics.".to_owned(),
            params: vec![],
        }],
    }
}

/// Runtime [`DevToolsPlugin`] inspecting live [`crate::Image`] nodes, cache hit/miss/decode
/// telemetry, memory estimates, and failed image loads.
pub struct ImageDevToolsPlugin {
    inner: ViewDevToolsPlugin,
    cache: Rc<RefCell<ImageInspectCache>>,
    recorder: ImageDevToolsRecorder,
}

impl ImageDevToolsPlugin {
    fn sync_store(&self, ctx: &PluginInspectContext<'_>) {
        self.cache.borrow_mut().nodes = inspect_image_nodes(ctx.store);
    }

    fn build_snapshot(&self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        let nodes = inspect_image_nodes(ctx.store);
        let url_count = nodes.iter().filter(|n| n.source_kind == "url").count();
        let resource_count = nodes
            .iter()
            .filter(|n| n.source_kind == "encoded-bytes")
            .count();
        let est_nodes_bytes: usize = nodes.iter().map(|n| n.estimated_bytes).sum();
        let tel = self.recorder.snapshot();
        let mem_bytes = if tel.resident_bytes > 0 {
            tel.resident_bytes
        } else {
            est_nodes_bytes
        };

        PluginValue::map([
            ("image_count", PluginValue::Int(nodes.len() as i64)),
            ("url_count", PluginValue::Int(url_count as i64)),
            ("resource_count", PluginValue::Int(resource_count as i64)),
            ("cache_hits", PluginValue::Int(tel.cache_hits as i64)),
            ("cache_misses", PluginValue::Int(tel.cache_misses as i64)),
            ("hit_rate_pct", PluginValue::Float(tel.hit_rate_pct())),
            ("decode_count", PluginValue::Int(tel.decode_count as i64)),
            (
                "decode_failures",
                PluginValue::Int(tel.decode_failures as i64),
            ),
            (
                "resident_entries",
                PluginValue::Int(tel.resident_entries as i64),
            ),
            (
                "memory_estimate_kib",
                PluginValue::Float(mem_bytes as f64 / 1024.0),
            ),
            (
                "images",
                PluginValue::list(nodes.iter().map(ImageNodeInfo::to_plugin_value)),
            ),
            (
                "failed_loads",
                PluginValue::list(
                    tel.failed_loads
                        .iter()
                        .map(ImageLoadFailure::to_plugin_value),
                ),
            ),
        ])
    }
}

/// Creates a ready-to-register `nv.image` [`ImageDevToolsPlugin`].
#[must_use]
pub fn image_devtools_plugin(recorder: Option<ImageDevToolsRecorder>) -> ImageDevToolsPlugin {
    let recorder = recorder.unwrap_or_default();
    let cache = Rc::new(RefCell::new(ImageInspectCache::default()));

    let ui_cache = Rc::clone(&cache);
    let ui_rec = recorder.clone();
    let sec_cache = Rc::clone(&cache);

    let inner = ViewDevToolsPlugin::new(image_meta(), move |ctx| {
        let local_rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();

        let rec_clear = ui_rec.clone();
        let rec_body = ui_rec.clone();
        let cache_body = Rc::clone(&ui_cache);

        let toolbar = dt_toolbar(
            pal,
            vec![dt_button("nv-image-clear-log", "Clear Log", pal, move || {
                rec_clear.clear_log();
                local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
            })],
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
            move |(nodes, tel): &(Vec<ImageNodeInfo>, ImageTelemetrySnapshot)| {
                render_image_tab(nodes, tel, pal)
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_node_section(move |_node_id, ctx| {
        let info = sec_cache.borrow().inspected_node.clone()?;
        let pal = move || ctx.palette();
        Some(render_image_node_section(&info, pal))
    });

    ImageDevToolsPlugin {
        inner,
        cache,
        recorder,
    }
}

impl DevToolsPlugin for ImageDevToolsPlugin {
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
                    ("failed_count", PluginValue::Int(0)),
                ]))
            }
            other => Err(format!(
                "unknown action `{other}` on plugin `{IMAGE_PLUGIN_ID}`"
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
        self.cache.borrow_mut().inspected_node = inspect_image_node(ctx.store, node_id);
        self.inner.render_node_section(node_id, ctx)
    }
}

fn render_image_tab(
    nodes: &[ImageNodeInfo],
    tel: &ImageTelemetrySnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let url_count = nodes.iter().filter(|n| n.source_kind == "url").count();
    let resource_count = nodes
        .iter()
        .filter(|n| n.source_kind == "encoded-bytes")
        .count();
    let est_nodes_bytes: usize = nodes.iter().map(|n| n.estimated_bytes).sum();
    let mem_kib = if tel.resident_bytes > 0 {
        tel.resident_kib()
    } else {
        est_nodes_bytes as f64 / 1024.0
    };

    let summary = dt_section(
        "Image Cache & Telemetry",
        pal,
        vec![
            dt_kv(
                "Live Image Nodes",
                format!(
                    "{} ({} URL, {} inline)",
                    nodes.len(),
                    url_count,
                    resource_count
                ),
                pal,
            ),
            dt_kv(
                "Cache Hits / Misses",
                format!(
                    "{} / {} ({:.1}%)",
                    tel.cache_hits,
                    tel.cache_misses,
                    tel.hit_rate_pct()
                ),
                pal,
            ),
            dt_kv(
                "Decodes / Failures",
                format!("{} / {}", tel.decode_count, tel.decode_failures),
                pal,
            ),
            dt_kv(
                "Cache Resident",
                format!("{} entries", tel.resident_entries),
                pal,
            ),
            dt_kv("Memory Estimate", format!("{mem_kib:.1} KiB"), pal),
        ],
    )
    .into_any_view();

    let node_rows: Vec<AnyView> = if nodes.is_empty() {
        vec![dt_empty("No live Image nodes in the inspected surface.", pal)]
    } else {
        nodes
            .iter()
            .map(|n| {
                let badge = dt_badge(format!("{:?}", n.fit), p.tag, p.bg_subtle);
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
                                "#{} · {} · {:?}",
                                n.node_id.raw(),
                                n.dimensions_label(),
                                n.sampling
                            )))
                            .child(badge),
                    )
                    .child(Text(format!(
                        "{} ({:.1} KiB)",
                        n.source_label,
                        n.estimated_kib()
                    )))
                    .into_any_view()
            })
            .collect()
    };

    let images_section =
        dt_section(format!("Live Images ({})", nodes.len()), pal, node_rows).into_any_view();

    let fail_rows: Vec<AnyView> = if tel.failed_loads.is_empty() {
        vec![dt_empty("No failed image loads.", pal)]
    } else {
        tel.failed_loads
            .iter()
            .rev()
            .map(|f| {
                let prefix = f
                    .node_id
                    .map_or_else(String::new, |id| format!("#{} ", id.raw()));
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0)
                            .padding_xy(4.0, 2.0),
                    )
                    .child(dt_badge("FAIL", p.error, p.error_bg))
                    .child(Text(format!("{prefix}{} — {}", f.source, f.reason)))
                    .into_any_view()
            })
            .collect()
    };

    let fails_section = dt_section(
        format!("Failed Image Loads ({})", tel.failed_loads.len()),
        pal,
        fail_rows,
    )
    .into_any_view();

    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0).width_pct(100.0))
        .child(summary)
        .child(images_section)
        .child(fails_section)
        .into_any_view()
}

fn render_image_node_section(
    info: &ImageNodeInfo,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let mut rows: Vec<AnyView> = vec![
        dt_kv("Source", info.source_label.clone(), pal),
        dt_kv("Kind", info.source_kind, pal),
        dt_kv("Dimensions", info.dimensions_label(), pal),
        dt_kv("Fit", format!("{:?}", info.fit), pal),
        dt_kv("Sampling", format!("{:?}", info.sampling), pal),
        dt_kv("Est. Memory", format!("{:.1} KiB", info.estimated_kib()), pal),
    ];
    if !info.alt.is_empty() {
        rows.push(dt_kv("Alt", info.alt.clone(), pal));
    }
    if let Some(c) = info.tint {
        rows.push(dt_kv(
            "Tint",
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                c.r(),
                c.g(),
                c.b(),
                c.a()
            ),
            pal,
        ));
    }
    dt_section("Image", pal, rows).into_any_view()
}
