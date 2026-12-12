//! Interactive `view!` + `NV02` [`ViewDevToolsPlugin`] for `nv.compositor`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::{
    CompositorDebugFlags, CompositorDevToolsCollector, CompositorStatsSnapshot,
    COMPOSITOR_HISTORY_CAPACITY, COMPOSITOR_PLUGIN_ID,
};

fn compositor_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: COMPOSITOR_PLUGIN_ID.to_owned(),
        title: "Compositor".to_owned(),
        category: "rendering".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "set_damage_overlay".to_owned(),
                description: "Enable or disable the compositor damage-rectangle debug overlay."
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "enabled".to_owned(),
                    kind: "bool".to_owned(),
                    required: true,
                    description: "Whether to highlight logical damage rectangles.".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "set_disable_culling".to_owned(),
                description: "Enable or disable compositor frustum culling.".to_owned(),
                params: vec![PluginParamDesc {
                    name: "enabled".to_owned(),
                    kind: "bool".to_owned(),
                    required: true,
                    description: "When true, bypasses viewport-band culling.".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "set_wireframe".to_owned(),
                description: "Enable or disable compositor chunk wireframe outlines.".to_owned(),
                params: vec![PluginParamDesc {
                    name: "enabled".to_owned(),
                    kind: "bool".to_owned(),
                    required: true,
                    description: "Whether to render chunk bounding wireframes.".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "clear_history".to_owned(),
                description: "Clear the 64-frame compositor diagnostics ring buffer.".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn require_bool_arg(args: &[(String, PluginValue)], name: &str) -> Result<bool, String> {
    args.iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.as_bool())
        .ok_or_else(|| format!("missing or non-bool argument `{name}`"))
}

/// Builds the runtime `nv.compositor` [`ViewDevToolsPlugin`] inspecting `collector`.
#[must_use]
pub fn compositor_devtools_plugin(collector: CompositorDevToolsCollector) -> ViewDevToolsPlugin {
    let ui_collector = collector.clone();
    let snap_collector = collector.clone();
    let act_collector = collector;

    ViewDevToolsPlugin::new(compositor_meta(), move |ctx| {
        let local_rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();

        let c_dmg_active = ui_collector.clone();
        let c_dmg_press = ui_collector.clone();
        let c_cull_active = ui_collector.clone();
        let c_cull_press = ui_collector.clone();
        let c_wire_active = ui_collector.clone();
        let c_wire_press = ui_collector.clone();
        let c_clear = ui_collector.clone();
        let c_body = ui_collector.clone();

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_chip(
                    "nv-comp-damage-overlay",
                    "Damage Overlay",
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = local_rev.get();
                        c_dmg_active.show_damage_rects()
                    },
                    pal,
                    move || {
                        let next = !c_dmg_press.show_damage_rects();
                        c_dmg_press.set_show_damage_rects(next);
                        local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                    },
                ),
                dt_chip(
                    "nv-comp-disable-culling",
                    "Disable Culling",
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = local_rev.get();
                        c_cull_active.debug_flags().disable_culling
                    },
                    pal,
                    move || {
                        let next = !c_cull_press.debug_flags().disable_culling;
                        c_cull_press.set_disable_culling(next);
                        local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                    },
                ),
                dt_chip(
                    "nv-comp-wireframe",
                    "Wireframe",
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = local_rev.get();
                        c_wire_active.debug_flags().wireframe
                    },
                    pal,
                    move || {
                        let next = !c_wire_press.debug_flags().wireframe;
                        c_wire_press.set_wireframe(next);
                        local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                    },
                ),
                dt_button("nv-comp-clear-history", "Clear History", pal, move || {
                    c_clear.clear_history();
                    local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = local_rev.get();
                c_body.snapshot_state()
            },
            move |(_, flags, history): &(u64, CompositorDebugFlags, Vec<CompositorStatsSnapshot>)| {
                render_compositor_body(*flags, history, pal)
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| snap_collector.to_plugin_value())
    .with_action_handler(move |action, args, _| match action {
        "set_damage_overlay" => {
            let enabled = require_bool_arg(args, "enabled")?;
            act_collector.set_show_damage_rects(enabled);
            Ok(act_collector.debug_flags().to_plugin_value())
        }
        "set_disable_culling" => {
            let enabled = require_bool_arg(args, "enabled")?;
            act_collector.set_disable_culling(enabled);
            Ok(act_collector.debug_flags().to_plugin_value())
        }
        "set_wireframe" => {
            let enabled = require_bool_arg(args, "enabled")?;
            act_collector.set_wireframe(enabled);
            Ok(act_collector.debug_flags().to_plugin_value())
        }
        "clear_history" => {
            act_collector.clear_history();
            Ok(PluginValue::map([
                ("cleared", PluginValue::Bool(true)),
                ("frame_count", PluginValue::Int(0)),
            ]))
        }
        other => Err(format!(
            "unknown action `{other}` on plugin `{COMPOSITOR_PLUGIN_ID}`"
        )),
    })
}

fn render_compositor_body(
    flags: CompositorDebugFlags,
    history: &[CompositorStatsSnapshot],
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let latest_section = match history.last().copied() {
        Some(latest) => {
            let p = pal();
            let repaint_badge = if latest.full_repaint {
                dt_badge("FULL REPAINT", p.warn, p.warn_bg)
            } else {
                dt_badge("PARTIAL", p.success, p.success_bg)
            };
            let bar_pct = latest.damage_area_pct.clamp(0.0, 100.0);
            let bar = damage_bar_view(bar_pct, pal);

            let header_row = Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(Text(format!("Frame #{}", latest.frame_id)))
                .child(repaint_badge)
                .into_any_view();

            dt_section(
                "Latest Frame",
                pal,
                vec![
                    header_row,
                    bar,
                    dt_kv("Paint Ops", latest.paint_ops.to_string(), pal),
                    dt_kv(
                        "Damage Rects",
                        format!("{} ({:.1}%)", latest.damage_rects, bar_pct),
                        pal,
                    ),
                    dt_kv(
                        "Property Tree Nodes",
                        latest.property_tree_nodes.to_string(),
                        pal,
                    ),
                    dt_kv(
                        "Stacking Contexts",
                        latest.stacking_contexts.to_string(),
                        pal,
                    ),
                    dt_kv("SDF Batches", latest.sdf_batches.to_string(), pal),
                    dt_kv("Culled Nodes", latest.culled_nodes.to_string(), pal),
                    dt_kv(
                        "Debug Overlays",
                        format!(
                            "damage={} culling_off={} wireframe={}",
                            flags.show_damage_rects, flags.disable_culling, flags.wireframe
                        ),
                        pal,
                    ),
                ],
            )
            .into_any_view()
        }
        None => dt_section(
            "Latest Frame",
            pal,
            vec![dt_empty("No compositor frames recorded yet.", pal)],
        )
        .into_any_view(),
    };

    let recent_rows: Vec<AnyView> = if history.is_empty() {
        vec![dt_empty("Frame history is empty.", pal)]
    } else {
        let p = pal();
        history
            .iter()
            .rev()
            .map(|f| {
                let badge = if f.full_repaint {
                    dt_badge("FULL", p.warn, p.warn_bg)
                } else {
                    dt_badge("PARTIAL", p.success, p.success_bg)
                };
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
                        "#{} · {} ops · {} rects ({:.1}%) · {} culled",
                        f.frame_id, f.paint_ops, f.damage_rects, f.damage_area_pct, f.culled_nodes
                    )))
                    .child(badge)
                    .into_any_view()
            })
            .collect()
    };

    let recent_section = dt_section(
        format!(
            "Recent Frames ({}/{COMPOSITOR_HISTORY_CAPACITY})",
            history.len()
        ),
        pal,
        recent_rows,
    )
    .into_any_view();

    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0).width_pct(100.0))
        .child(latest_section)
        .child(recent_section)
        .into_any_view()
}

fn damage_bar_view(pct: f32, pal: impl Fn() -> DtPalette + Copy + 'static) -> AnyView {
    let clamped = pct.clamp(0.0, 100.0);
    Node::new()
        .test_id("nv-comp-damage-bar")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(8.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
                .overflow(Overflow::Hidden)
        })
        .child(Node::new().style(move || {
            let p = pal();
            let fill = if clamped >= 75.0 {
                p.error
            } else if clamped >= 30.0 {
                p.warn
            } else {
                p.success
            };
            TypedStyle::new()
                .width_pct(clamped)
                .height_pct(100.0)
                .border_radius(4.0)
                .bg(fill)
        }))
        .into_any_view()
}
