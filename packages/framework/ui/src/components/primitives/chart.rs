//! Interactive cross-platform [`ChartView`] (`nv.chart`) with selection, hover/crosshair events,
//! custom value formatters, custom tooltip renderers, and Donut center content slots.

use std::borrow::Cow;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_charts::axes::format_axis_value;
use nativeview_charts::{
    ChartColorSlot, ChartEvent, ChartHit, ChartHitCache, ChartHoverEvent, ChartKind, ChartPalette,
    ChartSelection, ChartSpec, ChartValue, ChartYAxis, decode_chart_hover, decode_chart_selection,
    hit_test_chart_cached,
};
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, PointerEvents, Position};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, LeafNode, Match, ModifierList, Node, OptProp, OptTextProp,
    Prop, View, component, table_effect, table_value,
};

use crate::theme::use_theme;

/// Context passed to [`ChartView`]'s custom `render_tooltip` callback on hover/crosshair events.
#[derive(Clone)]
pub struct ChartTooltipContext {
    /// Detailed geometric hit-test result (`selection`, `kind`, `anchor_x`, `anchor_y`, `value`).
    pub hit: ChartHit,
    /// Display name of the matched series, treemap group, or heatmap row.
    pub series_name: String,
    /// Display label of the matched category, slice, tile, or cell.
    pub point_label: String,
    /// Formatted numeric metric value (via `format_value` callback or axis `AxisFormat`).
    pub formatted_value: String,
    /// Semantic [`ChartColorSlot`] of the matched element.
    pub color_slot: ChartColorSlot,
}

fn build_tooltip_context(
    spec: &ChartSpec,
    hit: ChartHit,
    format_value: Option<Callback<(usize, f32), String>>,
) -> ChartTooltipContext {
    let si = hit.selection.group_idx as usize;
    let pi = hit.selection.item_idx as usize;
    let (series_name, point_label, color_slot, axis_fmt) = match spec.kind {
        ChartKind::Treemap => {
            let grp = spec.treemap_groups.get(si);
            let item = grp.and_then(|g| g.items.get(pi));
            (
                grp.map_or_else(String::new, |g| g.label.clone()),
                item.map_or_else(String::new, |it| it.label.clone()),
                item.map_or(ChartColorSlot::Series0, |it| it.color_slot),
                spec.y_format,
            )
        }
        ChartKind::Heatmap => {
            let cell = spec
                .heatmap_cells
                .iter()
                .find(|c| c.row as usize == si && c.col as usize == pi);
            (
                spec.y_labels.get(si).cloned().unwrap_or_default(),
                spec.x_labels.get(pi).cloned().unwrap_or_default(),
                cell.map_or(ChartColorSlot::Series0, |c| c.color_slot),
                spec.y_format,
            )
        }
        ChartKind::Pie | ChartKind::Donut => {
            let pt = spec.series.first().and_then(|s| s.points.get(pi));
            let label = pt
                .map(|p| p.label.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| format!("Slice {}", pi + 1));
            let slot = pt
                .and_then(|p| p.color_slot)
                .unwrap_or_else(|| ChartColorSlot::series(pi));
            (String::new(), label, slot, spec.y_format)
        }
        _ => {
            let ser = spec.series.get(si);
            let pt = ser.and_then(|s| s.points.get(pi));
            let label = pt
                .map(|p| p.label.clone())
                .filter(|l| !l.is_empty())
                .or_else(|| spec.x_labels.get(pi).cloned())
                .unwrap_or_else(|| format!("#{}", pi + 1));
            let slot = pt
                .and_then(|p| p.color_slot)
                .or_else(|| ser.map(|s| s.color_slot))
                .unwrap_or_else(|| ChartColorSlot::series(si));
            let fmt = if spec.kind == ChartKind::Composed
                && ser.is_some_and(|s| s.y_axis == ChartYAxis::Right)
            {
                spec.y2_format
            } else {
                spec.y_format
            };
            (
                ser.map_or_else(String::new, |s| s.name.clone()),
                label,
                slot,
                fmt,
            )
        }
    };

    let formatted_value = format_value
        .and_then(|cb| cb.try_call((si, hit.value)))
        .unwrap_or_else(|| format_axis_value(f64::from(hit.value), axis_fmt));

    ChartTooltipContext {
        hit,
        series_name,
        point_label,
        formatted_value,
        color_slot,
    }
}

/// Maps container-local pointer `(px, py)` inside `(cw, ch)` into SVG `viewBox (vw, vh)`
/// coordinates under `preserveAspectRatio="xMidYMid meet"` letterboxing.
#[inline]
fn map_pointer_to_viewbox(px: f32, py: f32, cw: f32, ch: f32, vw: f32, vh: f32) -> (f32, f32) {
    if cw <= 1.0 || ch <= 1.0 || vw <= 1.0 || vh <= 1.0 {
        return (px, py);
    }
    let scale = (cw / vw).min(ch / vh);
    let ox = (cw - vw * scale) * 0.5;
    let oy = (ch - vh * scale) * 0.5;
    ((px - ox) / scale, (py - oy) / scale)
}

/// Maps SVG `viewBox (vw, vh)` anchor `(ax, ay)` back into container-local `(cw, ch)` pixels.
#[inline]
fn map_viewbox_to_container(ax: f32, ay: f32, cw: f32, ch: f32, vw: f32, vh: f32) -> (f32, f32) {
    if cw <= 1.0 || ch <= 1.0 || vw <= 1.0 || vh <= 1.0 {
        return (ax, ay);
    }
    let scale = (cw / vw).min(ch / vh);
    let ox = (cw - vw * scale) * 0.5;
    let oy = (ch - vh * scale) * 0.5;
    (ox + ax * scale, oy + ay * scale)
}

#[inline]
fn web_default_viewbox(kind: ChartKind) -> (f32, f32) {
    kind.default_viewbox()
}

/// Cross-platform interactive data visualization (`nv.chart`) backed by `nativeview-charts` across
/// Web, Skia, Apple, Android, Desktop C++, Flutter, and TUI.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ChartView(
    spec: Prop<ChartSpec>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] aria_label: OptTextProp,
    #[prop(default)] palette: OptProp<ChartPalette>,
    #[prop(default)] selected: OptProp<ChartSelection>,
    #[prop(default)] hovered: OptProp<ChartSelection>,
    #[prop(default)] show_crosshair: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<ChartSelection>>,
    #[prop(optional, strip_option, into)] on_hover: Option<Callback<Option<ChartHoverEvent>>>,
    #[prop(optional, strip_option, into)] format_value: Option<Callback<(usize, f32), String>>,
    #[prop(optional, strip_option, into)] render_tooltip: Option<
        Callback<ChartTooltipContext, AnyView>,
    >,
    #[prop(optional, strip_option)] center_content: Option<AnyView>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let spec_copy = spec.into_copy();
    let title_copy = title.into_copy();
    let aria_copy = aria_label.into_copy();
    let palette_copy = palette.into_copy();
    let selected_copy = selected.into_copy();
    let hovered_copy = hovered.into_copy();
    let show_crosshair_copy = show_crosshair.into_copy();
    let nv_style = nv_style.into_copy();

    let active_hit: LocalSignal<Option<ChartHit>> = LocalSignal::new(None);
    let wants_hover = on_hover.is_some() || render_tooltip.is_some();

    let compute_style = move || {
        let theme = use_theme();
        let default_h = match spec_copy.with(|s| s.kind) {
            ChartKind::Sparkline => 28.0,
            ChartKind::Pie | ChartKind::Donut => 220.0,
            _ => 200.0,
        };
        let scaled_default_h = theme.scaled_control_px(default_h);
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(scaled_default_h)
            .color(theme.text.primary)
            .merge_opt(nv_style.get().as_ref())
    };

    let row_prop = Prop::Derived(Box::new(move || {
        let theme = use_theme();
        let mut s = spec_copy.get();
        if let Some(show) = show_crosshair_copy.get() {
            s.show_crosshair = show;
        }
        let eff_hover = untrack(|| {
            hovered_copy
                .get()
                .or_else(|| active_hit.peek().map(|h| h.selection))
        });
        ChartValue {
            spec: Some(s),
            palette: Some(palette_copy.get().unwrap_or(theme.charts)),
            title: title_copy.get().map(Cow::into_owned).unwrap_or_default(),
            aria_label: aria_copy.get().map(Cow::into_owned).unwrap_or_default(),
            ..Default::default()
        }
        .with_selection(selected_copy.get())
        .with_hovered(eff_hover)
    }));

    let label_prop = OptTextProp::Derived(Box::new(move || {
        aria_copy.get().or_else(|| title_copy.get())
    }));

    let initial_style = untrack(compute_style);
    let (style_w, style_h) = initial_style.explicit_points_size();
    let resolve_web_vb = move |kind: ChartKind| -> (f32, f32) {
        let (def_vw, def_vh) = web_default_viewbox(kind);
        let (sw, sh) = untrack(compute_style).explicit_points_size();
        (sw.unwrap_or(def_vw), sh.unwrap_or(def_vh))
    };
    let (def_w, def_h) = untrack(|| {
        let theme = use_theme();
        let kind = spec_copy.with(|s| s.kind);
        let w = match kind {
            ChartKind::Sparkline => 120.0,
            ChartKind::Pie | ChartKind::Donut => 280.0,
            _ => 640.0,
        };
        let h = theme.scaled_control_px(match kind {
            ChartKind::Sparkline => 28.0,
            ChartKind::Pie | ChartKind::Donut => 220.0,
            _ => 200.0,
        });
        (w, h)
    });
    let measured_rect = LocalSignal::new((
        0.0f32,
        0.0f32,
        style_w.unwrap_or(def_w),
        style_h.unwrap_or(def_h),
    ));
    let hit_cache: Rc<RefCell<ChartHitCache>> = Rc::new(RefCell::new(ChartHitCache::default()));

    let mut leaf = LeafNode::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Region).label(label_prop))
        .with(table_value::<ChartValue, _>(row_prop))
        .with(table_effect(
            move || {
                hovered_copy
                    .get()
                    .or_else(|| active_hit.get().map(|h| h.selection))
            },
            |tx, node, hov: &Option<ChartSelection>| {
                tx.edit::<nativeview_charts::Chart>(node)
                    .hovered_group(hov.map(|s| s.group_idx))
                    .hovered_item(hov.map(|s| s.item_idx));
            },
        ))
        .style(compute_style)
        .with(with);

    let needs_layout =
        (on_select.is_some() && !nativeview_style::PlatformKind::runtime().is_web()) || wants_hover;
    if needs_layout {
        leaf = leaf.on_layout(move |cx| {
            let ev = cx.event();
            let w = ev.width();
            let h = ev.height();
            if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 {
                let _ = measured_rect.try_set((ev.x(), ev.y(), w, h));
            }
        });
    }

    if let Some(cb) = on_select {
        leaf = leaf.on_event::<nativeview_charts::Chart>(ChartEvent::Select, move |cx| {
            if let Some(sel) = decode_chart_selection(&cx.event().payload()) {
                let _ = cb.try_call(sel);
            }
        });
        if !nativeview_style::PlatformKind::runtime().is_web() {
            let cache_sel = Rc::clone(&hit_cache);
            leaf = leaf.on_pointer(InteractionEvent::PointerDown, move |cx| {
                let ev = cx.event();
                if ev.pointer_button() != 0 {
                    return;
                }
                let (lx, ly, w, h) = measured_rect.peek();
                let px = ev.target_norm_x().map_or_else(|| ev.x() - lx, |nx| nx * w);
                let py = ev.target_norm_y().map_or_else(|| ev.y() - ly, |ny| ny * h);
                let hit = untrack(|| {
                    spec_copy.with(|s| {
                        hit_test_chart_cached(s, w, h, px, py, &mut cache_sel.borrow_mut())
                    })
                });
                if let Some(h) = hit {
                    let _ = cb.try_call(h.selection);
                }
            });
        }
    }

    if wants_hover {
        let cache_mv = Rc::clone(&hit_cache);
        leaf = leaf
            .on_event::<nativeview_charts::Chart>(ChartEvent::Hover, move |cx| {
                if let Some(ev) = decode_chart_hover(&cx.event().payload()) {
                    let hit = ChartHit {
                        selection: ev.selection,
                        kind: untrack(|| spec_copy.with(|s| s.kind)),
                        anchor_x: ev.anchor_x,
                        anchor_y: ev.anchor_y,
                        value: ev.value,
                        category_idx: ev.selection.item_idx as usize,
                    };
                    if active_hit.peek() != Some(hit) {
                        let _ = active_hit.try_set(Some(hit));
                        if let Some(cb) = on_hover {
                            let _ = cb.try_call(Some(ev));
                        }
                    }
                }
            })
            .on_event::<nativeview_charts::Chart>(ChartEvent::HoverLeave, move |_| {
                if active_hit.peek().is_some() {
                    let _ = active_hit.try_set(None);
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(None);
                    }
                }
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let ev = cx.event();
                let (lx, ly, w, h) = measured_rect.peek();
                let raw_x = ev.target_norm_x().map_or_else(|| ev.x() - lx, |nx| nx * w);
                let raw_y = ev.target_norm_y().map_or_else(|| ev.y() - ly, |ny| ny * h);
                let is_web = nativeview_style::PlatformKind::runtime().is_web();
                let hit = untrack(|| {
                    spec_copy.with(|s| {
                        let (hw, hh, px, py) = if is_web {
                            let (vw, vh) = resolve_web_vb(s.kind);
                            let (vx, vy) = map_pointer_to_viewbox(raw_x, raw_y, w, h, vw, vh);
                            (vw, vh, vx, vy)
                        } else {
                            (w, h, raw_x, raw_y)
                        };
                        hit_test_chart_cached(s, hw, hh, px, py, &mut cache_mv.borrow_mut())
                    })
                });
                if active_hit.peek() != hit {
                    let _ = active_hit.try_set(hit);
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(hit.map(ChartHit::to_hover_event));
                    }
                }
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                if active_hit.peek().is_some() {
                    let _ = active_hit.try_set(None);
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(None);
                    }
                }
            });
    }

    if render_tooltip.is_none() && center_content.is_none() {
        return leaf.into_any_view();
    }

    let mut wrapper = Node::new()
        .data_slot("chart-container")
        .style(move || {
            TypedStyle::new()
                .position(Position::Relative)
                .width_pct(100.0)
                .min_width_px(0.0)
        })
        .child(leaf);

    if let Some(center) = center_content {
        wrapper = wrapper.child(
            Node::new()
                .data_slot("chart-center-slot")
                .style(move || {
                    TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .pointer_events(PointerEvents::None)
                        .justify_content(nativeview_abi::FlexJustify::Center)
                        .align_items(nativeview_abi::FlexAlign::Center)
                })
                .child(center),
        );
    }

    if let Some(tooltip_cb) = render_tooltip {
        let tooltip_overlay = Match::new(
            move || active_hit.get(),
            move |hit_opt| {
                let Some(hit) = *hit_opt else {
                    return Node::new().into_any_view();
                };
                let ctx = spec_copy.with(|s| build_tooltip_context(s, hit, format_value));
                let body = tooltip_cb
                    .try_render(ctx)
                    .unwrap_or_else(|| Node::new().into_any_view());
                Node::new()
                    .data_slot("chart-tooltip")
                    .style(move || {
                        let (_, _, w, h) = measured_rect.get();
                        let (ax, ay) = if nativeview_style::PlatformKind::runtime().is_web() {
                            let (vw, vh) = resolve_web_vb(hit.kind);
                            map_viewbox_to_container(hit.anchor_x, hit.anchor_y, w, h, vw, vh)
                        } else {
                            (hit.anchor_x, hit.anchor_y)
                        };
                        let tip_w = (w * 0.35).clamp(96.0, 180.0);
                        let tip_h = (h * 0.24).clamp(44.0, 72.0);
                        let flip_left = w > 1.0 && ax > w * 0.72;
                        let left_px = if flip_left {
                            (ax - tip_w - 8.0).max(6.0)
                        } else {
                            (ax + 10.0).min((w - tip_w - 6.0).max(6.0))
                        };
                        let desired_top = if ay > tip_h + 12.0 {
                            ay - tip_h - 8.0
                        } else {
                            ay + 12.0
                        };
                        let top_px = desired_top.clamp(6.0, (h - tip_h - 6.0).max(6.0));
                        TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_left_px(left_px)
                            .inset_top_px(top_px)
                            .pointer_events(PointerEvents::None)
                    })
                    .child(body)
                    .into_any_view()
            },
        );
        wrapper = wrapper.child(tooltip_overlay);
    }

    wrapper.into_any_view()
}
