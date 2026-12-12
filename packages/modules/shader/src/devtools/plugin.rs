//! Interactive `view!` + `NV02` [`DevToolsPlugin`] and `Elements` node inspector for `nv.shader`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, NodeId};
use nativeview_engine::devtools::{
    DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc,
    PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::{
    inspect_shader_node, inspect_shader_nodes, ShaderDevToolsController, ShaderDiagnostic,
    ShaderDiagnosticSeverity, ShaderNodeInfo, SHADER_PLUGIN_ID,
};

#[derive(Default)]
struct ShaderInspectCache {
    nodes: Vec<ShaderNodeInfo>,
    inspected_node: Option<ShaderNodeInfo>,
}

fn shader_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: SHADER_PLUGIN_ID.to_owned(),
        title: "Shaders".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![
            PluginActionDesc {
                name: "list_shaders".to_owned(),
                description:
                    "List all live Shader nodes with preset/source, flags, and decoded uniforms."
                        .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "set_paused".to_owned(),
                description:
                    "Pause or resume all shaders globally, or a single Shader node when node_id is supplied."
                        .to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "paused".to_owned(),
                        kind: "bool".to_owned(),
                        required: true,
                        description: "Whether animation should be paused.".to_owned(),
                    },
                    PluginParamDesc {
                        name: "node_id".to_owned(),
                        kind: "int".to_owned(),
                        required: false,
                        description:
                            "Optional raw NodeId to pause/resume individually (omit for global Pause All)."
                                .to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "clear_diagnostics".to_owned(),
                description: "Clear recorded shader compile and validation diagnostics.".to_owned(),
                params: vec![],
            },
        ],
    }
}

/// Runtime [`DevToolsPlugin`] for inspecting live [`crate::Shader`] nodes, decoded uniforms,
/// pause controls, and compile diagnostics across `NV02` DevTools UI, `Elements`, and headless CLI/MCP.
pub struct ShaderDevToolsPlugin {
    inner: ViewDevToolsPlugin,
    cache: Rc<RefCell<ShaderInspectCache>>,
    controller: ShaderDevToolsController,
}

impl ShaderDevToolsPlugin {
    fn sync_store(&self, ctx: &PluginInspectContext<'_>) {
        let nodes = inspect_shader_nodes(ctx.store, &self.controller);
        self.cache.borrow_mut().nodes = nodes;
    }

    fn build_snapshot(&self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        let nodes = inspect_shader_nodes(ctx.store, &self.controller);
        let diags = self.controller.diagnostics();
        PluginValue::map([
            ("all_paused", PluginValue::Bool(self.controller.is_all_paused())),
            ("shader_count", PluginValue::Int(nodes.len() as i64)),
            (
                "shaders",
                PluginValue::list(nodes.iter().map(ShaderNodeInfo::to_plugin_value)),
            ),
            ("diagnostic_count", PluginValue::Int(diags.len() as i64)),
            (
                "diagnostics",
                PluginValue::list(diags.iter().map(ShaderDiagnostic::to_plugin_value)),
            ),
        ])
    }
}

/// Creates a ready-to-register `nv.shader` [`ShaderDevToolsPlugin`].
///
/// Pass `Some(controller)` to share pause/uniform overrides and compile diagnostics with a host
/// shader renderer, or `None` to create a standalone default controller.
#[must_use]
pub fn shader_devtools_plugin(
    controller: Option<ShaderDevToolsController>,
) -> ShaderDevToolsPlugin {
    let controller = controller.unwrap_or_default();
    let cache = Rc::new(RefCell::new(ShaderInspectCache::default()));

    let ui_cache = Rc::clone(&cache);
    let ui_ctrl = controller.clone();
    let sec_cache = Rc::clone(&cache);

    let inner = ViewDevToolsPlugin::new(shader_meta(), move |ctx| {
        let local_rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();

        let ctrl_pause_active = ui_ctrl.clone();
        let ctrl_pause_press = ui_ctrl.clone();
        let ctrl_resume_press = ui_ctrl.clone();
        let ctrl_clear_press = ui_ctrl.clone();
        let ctrl_body = ui_ctrl.clone();
        let cache_body = Rc::clone(&ui_cache);

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_chip(
                    "nv-shader-pause-all",
                    "Pause All",
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = local_rev.get();
                        ctrl_pause_active.is_all_paused()
                    },
                    pal,
                    move || {
                        ctrl_pause_press.set_all_paused(true);
                        local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                    },
                ),
                dt_button("nv-shader-resume-all", "Resume All", pal, move || {
                    ctrl_resume_press.set_all_paused(false);
                    local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                }),
                dt_button(
                    "nv-shader-clear-diags",
                    "Clear Diagnostics",
                    pal,
                    move || {
                        ctrl_clear_press.clear_diagnostics();
                        local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                    },
                ),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = local_rev.get();
                let all_paused = ctrl_body.is_all_paused();
                let diags = ctrl_body.diagnostics();
                let nodes: Vec<ShaderNodeInfo> = cache_body
                    .borrow()
                    .nodes
                    .iter()
                    .map(|n| {
                        let mut copy = n.clone();
                        if let Some(id) = NodeId::from_raw(copy.node_id) {
                            copy.effective_paused = ctrl_body.effective_paused(id, copy.paused);
                        }
                        copy
                    })
                    .collect();
                (all_paused, nodes, diags)
            },
            move |(all_paused, nodes, diags): &(bool, Vec<ShaderNodeInfo>, Vec<ShaderDiagnostic>)| {
                render_shader_tab(*all_paused, nodes, diags, pal)
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_node_section(move |_node_id, ctx| {
        let info = sec_cache.borrow().inspected_node.clone()?;
        let pal = move || ctx.palette();
        Some(render_shader_node_section(&info, pal))
    });

    ShaderDevToolsPlugin {
        inner,
        cache,
        controller,
    }
}

impl DevToolsPlugin for ShaderDevToolsPlugin {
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
        args: &[(String, PluginValue)],
        ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        self.sync_store(ctx);
        match action {
            "list_shaders" => {
                let nodes = &self.cache.borrow().nodes;
                Ok(PluginValue::map([
                    ("shader_count", PluginValue::Int(nodes.len() as i64)),
                    (
                        "shaders",
                        PluginValue::list(nodes.iter().map(ShaderNodeInfo::to_plugin_value)),
                    ),
                ]))
            }
            "set_paused" => {
                let paused = args
                    .iter()
                    .find(|(k, _)| k == "paused")
                    .and_then(|(_, v)| v.as_bool())
                    .ok_or_else(|| "missing or non-bool argument `paused`".to_owned())?;
                if let Some((_, raw_id)) = args.iter().find(|(k, _)| k == "node_id") {
                    let nid = raw_id
                        .as_i64()
                        .and_then(|n| u32::try_from(n).ok())
                        .and_then(NodeId::from_raw)
                        .ok_or_else(|| "invalid `node_id` argument".to_owned())?;
                    self.controller.set_node_paused(nid, Some(paused));
                    Ok(PluginValue::map([
                        ("node_id", PluginValue::Int(i64::from(nid.raw()))),
                        ("paused", PluginValue::Bool(paused)),
                    ]))
                } else {
                    self.controller.set_all_paused(paused);
                    Ok(PluginValue::map([("all_paused", PluginValue::Bool(paused))]))
                }
            }
            "clear_diagnostics" => {
                self.controller.clear_diagnostics();
                Ok(PluginValue::map([
                    ("cleared", PluginValue::Bool(true)),
                    ("diagnostic_count", PluginValue::Int(0)),
                ]))
            }
            other => Err(format!(
                "unknown action `{other}` on plugin `{SHADER_PLUGIN_ID}`"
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
        let info = inspect_shader_node(ctx.store, node_id, &self.controller);
        self.cache.borrow_mut().inspected_node = info;
        self.inner.render_node_section(node_id, ctx)
    }
}

fn render_shader_tab(
    all_paused: bool,
    nodes: &[ShaderNodeInfo],
    diags: &[ShaderDiagnostic],
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let running = nodes
        .iter()
        .filter(|n| n.animate && !n.effective_paused)
        .count();

    let summary = dt_section(
        "Shader Summary",
        pal,
        vec![
            dt_kv("Live Shaders", nodes.len().to_string(), pal),
            dt_kv("Animating", running.to_string(), pal),
            dt_kv(
                "Global State",
                if all_paused { "PAUSED" } else { "RUNNING" },
                pal,
            ),
            dt_kv("Diagnostics", diags.len().to_string(), pal),
        ],
    )
    .into_any_view();

    let shader_rows: Vec<AnyView> = if nodes.is_empty() {
        vec![dt_empty("No live Shader nodes in the inspected surface.", pal)]
    } else {
        nodes
            .iter()
            .map(|n| {
                let status_badge = if n.effective_paused {
                    dt_badge("PAUSED", p.warn, p.warn_bg)
                } else if n.animate {
                    dt_badge("ANIMATE", p.success, p.success_bg)
                } else {
                    dt_badge("STATIC", p.text_muted, p.bg_elevated)
                };
                let uniform_summary = if n.uniforms.is_empty() {
                    "0 uniforms".to_owned()
                } else {
                    let preview: Vec<String> = n
                        .uniforms
                        .iter()
                        .take(4)
                        .map(|u| format!("{}={}", u.name, u.formatted))
                        .collect();
                    format!("{} uniforms: {}", n.uniforms.len(), preview.join(", "))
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
                                "#{} · {} · t={:.2}s",
                                n.node_id,
                                n.program_label(),
                                n.time_s
                            )))
                            .child(status_badge),
                    )
                    .child(Text(uniform_summary))
                    .into_any_view()
            })
            .collect()
    };

    let shaders_section =
        dt_section(format!("Live Shaders ({})", nodes.len()), pal, shader_rows).into_any_view();

    let diag_rows: Vec<AnyView> = if diags.is_empty() {
        vec![dt_empty("No shader compile diagnostics.", pal)]
    } else {
        diags
            .iter()
            .rev()
            .map(|d| {
                let badge = match d.severity {
                    ShaderDiagnosticSeverity::Error => dt_badge("ERROR", p.error, p.error_bg),
                    ShaderDiagnosticSeverity::Warning => dt_badge("WARN", p.warn, p.warn_bg),
                };
                let prefix = match (d.node_id, d.language) {
                    (Some(id), Some(lang)) => format!("#{id} [{}] ", lang.as_str()),
                    (Some(id), None) => format!("#{id} "),
                    (None, Some(lang)) => format!("[{}] ", lang.as_str()),
                    (None, None) => String::new(),
                };
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0)
                            .padding_xy(4.0, 2.0),
                    )
                    .child(badge)
                    .child(Text(format!("{prefix}{}", d.message)))
                    .into_any_view()
            })
            .collect()
    };

    let diags_section = dt_section(
        format!("Compile Diagnostics ({})", diags.len()),
        pal,
        diag_rows,
    )
    .into_any_view();

    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0).width_pct(100.0))
        .child(summary)
        .child(shaders_section)
        .child(diags_section)
        .into_any_view()
}

fn render_shader_node_section(
    info: &ShaderNodeInfo,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let mut rows: Vec<AnyView> = vec![
        dt_kv("Program", info.program_label(), pal),
        dt_kv("Time (iTime)", format!("{:.3}s", info.time_s), pal),
        dt_kv(
            "Flags",
            format!(
                "animate={} paused={} clip={}",
                info.animate, info.effective_paused, info.clip_to_bounds
            ),
            pal,
        ),
    ];
    if let Some(hash) = info.source_hash {
        rows.push(dt_kv("Source Hash", format!("0x{hash:016x}"), pal));
    }
    if info.uniforms.is_empty() {
        rows.push(dt_empty("No uniforms bound.", pal));
    } else {
        for u in &info.uniforms {
            let label = if u.overridden {
                format!("{} ({} · override)", u.name, u.kind)
            } else {
                format!("{} ({})", u.name, u.kind)
            };
            rows.push(dt_kv(label, u.formatted.clone(), pal));
        }
    }
    dt_section("Shader", pal, rows).into_any_view()
}
