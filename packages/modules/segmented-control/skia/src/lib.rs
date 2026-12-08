//! Skia adapter for `nativeview-segmented-control` (`SkiaTableSystem`).
//!
//! Paints a rounded track, elevated active pill (tinted when `tint` is set, otherwise using the
//! light/dark pill surface color), subtle dividers between adjacent unselected segments, and crisp
//! centered segment labels when a [`SegmentedControl`] node has no visual children. Also provides
//! zero-allocation pointer click hit-testing and RTL-aware keyboard dispatch helpers emitting
//! [`SegmentedControlEvent::Change`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_segmented_control::policy::{
    segmented_control_border_color, segmented_control_disabled_alpha,
    segmented_control_inner_inset, segmented_control_outer_radius, segmented_control_pill_color,
    segmented_control_pill_radius, segmented_control_text_color, segmented_control_track_color,
};
use nativeview_segmented_control::{
    MAX_SEGMENTS, SegmentedControl, SegmentedControlEventBufExt, read_segmented_options,
    resolve_segment_nav_key, segment_index_from_norm,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Direction, Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use skia_safe::{ClipOp, Color, Paint, PaintStyle, RRect, Rect};

/// Resolves explicit `Layout::direction` from `node` or its ancestors (`None` if all inherit).
#[inline]
fn is_effective_rtl(store: &NodeStore, mut node: NodeId) -> Option<bool> {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return Some(true),
                Direction::Ltr => return Some(false),
                Direction::Inherit => {}
            }
        }
        let parent = store.parent(node)?;
        if parent == node {
            return None;
        }
        node = parent;
    }
}

#[inline]
fn to_sk_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

#[inline]
fn luma(c: Rgba) -> u32 {
    (u32::from(c.r()) * 299 + u32::from(c.g()) * 587 + u32::from(c.b()) * 114) / 1000
}

#[inline]
fn composite_over(fg: Rgba, bg: Rgba) -> Rgba {
    let a = u32::from(fg.a());
    if a == 255 {
        return fg;
    }
    let inv = 255 - a;
    let r = ((u32::from(fg.r()) * a + u32::from(bg.r()) * inv) / 255) as u8;
    let g = ((u32::from(fg.g()) * a + u32::from(bg.g()) * inv) / 255) as u8;
    let b = ((u32::from(fg.b()) * a + u32::from(bg.b()) * inv) / 255) as u8;
    Rgba::rgb(r, g, b)
}

#[inline]
fn contrasting_text_on(bg: Rgba, surface: Rgba) -> Rgba {
    let effective = composite_over(bg, surface);
    if luma(effective) >= 150 {
        Rgba::rgb(0x0F, 0x17, 0x2A)
    } else {
        Rgba::WHITE
    }
}

/// Hit-tests a node-local horizontal coordinate `local_x` inside a control of `width` pixels
/// against the equal-width segments of `node`, returning the enabled segment index if hit.
///
/// Performs zero heap allocations and respects `is_rtl` ordering and disabled states.
#[inline]
pub fn hit_test_segment(
    store: &NodeStore,
    node: NodeId,
    local_x: f32,
    width: f32,
    is_rtl: bool,
) -> Option<usize> {
    if !local_x.is_finite() || !width.is_finite() || width <= 0.0 || local_x < 0.0 || local_x > width
    {
        return None;
    }
    let row = store.try_row::<SegmentedControl>(node)?;
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return None;
    }
    let view = read_segmented_options(store, row.options())?;
    let count = view.len().min(MAX_SEGMENTS);
    if count == 0 {
        return None;
    }
    let eff_rtl = is_effective_rtl(store, node).unwrap_or(is_rtl);
    let idx = segment_index_from_norm(local_x / width, count, eff_rtl)?;
    let opt = view.get(idx)?;
    (!opt.disabled).then_some(idx)
}

/// Handles a primary pointer click at `(local_x, width)` on `node`, appending a
/// [`nativeview_segmented_control::SegmentedControlEvent::Change`] event to `out` when an enabled
/// segment is hit.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_pointer_click(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    local_x: f32,
    width: f32,
    is_rtl: bool,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(idx) = hit_test_segment(store, node, local_x, width, is_rtl) else {
        return false;
    };
    let cur = store
        .try_row::<SegmentedControl>(node)
        .and_then(|r| (r.selected_index() >= 0).then_some(r.selected_index() as usize));
    if cur == Some(idx) {
        return false;
    }
    out.push_segmented_control_change(surface, node, timestamp, Some(idx));
    true
}

/// Handles RTL-aware `ArrowLeft`, `ArrowRight`, `Home`, and `End` keyboard navigation on `node`,
/// skipping disabled segments and appending a `SegmentedControlEvent::Change` event to `out` when
/// selection moves to a different enabled segment.
#[inline]
pub fn dispatch_key_down(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    key: &str,
    is_rtl: bool,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<SegmentedControl>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let Some(view) = read_segmented_options(store, row.options()) else {
        return false;
    };
    let count = view.len().min(MAX_SEGMENTS);
    if count == 0 {
        return false;
    }
    let raw_sel = row.selected_index();
    let cur = (raw_sel >= 0 && (raw_sel as usize) < count).then_some(raw_sel as usize);
    let eff_rtl = is_effective_rtl(store, node).unwrap_or(is_rtl);
    let Some(next) = resolve_segment_nav_key(key, cur, view.disabled_mask(), count, eff_rtl) else {
        return false;
    };
    if Some(next) == cur {
        return false;
    }
    out.push_segmented_control_change(surface, node, timestamp, Some(next));
    true
}

/// [`SkiaTableSystem`] plugin painting standalone [`SegmentedControl`] (`nv.segmented_control`)
/// controls via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct SegmentedControlSkiaSystem;

impl SkiaTableSystem for SegmentedControlSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        SegmentedControl::slot()
    }

    #[inline]
    fn composites_src_over(&self) -> bool {
        true
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(
            Visual::slot().bit()
                | Typography::slot().bit()
                | Interaction::slot().bit()
                | Layout::slot().bit(),
        )
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let typo = store.try_row::<Typography>(node);
        let exp_bw = vis
            .as_ref()
            .map(|v| v.border_width())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(0.0);
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = exp_bw > 0.0;
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);

        let explicit_zero_radius = vis.as_ref().is_some_and(|v| {
            v.border_radius() == 0.0
                && !has_explicit_bg
                && !has_explicit_border
                && !has_explicit_opacity
                && v.z_index().is_none()
                && v.box_shadows().is_none()
                && v.outline_width() <= 0.0
                && v.visibility() == Visibility::Inherit
                && v.overflow_x() == Overflow::Visible
                && v.overflow_y() == Overflow::Visible
        });
        let outer_radius = vis
            .as_ref()
            .map(|v| v.border_radius())
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or_else(|| {
                if explicit_zero_radius {
                    0.0
                } else {
                    segmented_control_outer_radius()
                }
            })
            .min(h * 0.5)
            .min(w * 0.5);

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let use_disabled_layer = disabled && !has_explicit_opacity;
        let is_rtl = is_effective_rtl(store, node).unwrap_or_else(|| target.is_rtl());
        let is_dark = target.is_dark_color_scheme();
        let tint = row.tint();

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, segmented_control_disabled_alpha());
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        // 1. Rounded track background.
        if !has_explicit_bg {
            let track = segmented_control_track_color(is_dark);
            if track.a() > 0 {
                paint.set_style(PaintStyle::Fill).set_color(to_sk_color(track));
                let rrect = RRect::new_rect_xy(
                    Rect::from_xywh(0.0, 0.0, w, h),
                    outer_radius,
                    outer_radius,
                );
                canvas.draw_rrect(rrect, &paint);
            }
        }

        // 2. Subtle outer track border.
        let border_color = segmented_control_border_color(is_dark);
        if !has_explicit_border {
            let bw = 1.0_f32.min(w * 0.25).min(h * 0.25);
            let half = bw * 0.5;
            let inner_r = (outer_radius - half).max(0.0);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(bw)
                .set_color(to_sk_color(border_color));
            let stroke_rrect = RRect::new_rect_xy(
                Rect::from_xywh(half, half, (w - bw).max(0.0), (h - bw).max(0.0)),
                inner_r,
                inner_r,
            );
            canvas.draw_rrect(stroke_rrect, &paint);
        }

        // 3. Segments: dividers, elevated active pill, and centered labels.
        if let Some(view) = read_segmented_options(store, row.options()) {
            let count = view.len().min(MAX_SEGMENTS);
            if count > 0 {
                let inset = (segmented_control_inner_inset() + exp_bw)
                    .min(w * 0.25)
                    .min(h * 0.25);
                let inner_w = (w - inset * 2.0).max(0.0);
                let inner_h = (h - inset * 2.0).max(0.0);
                let seg_w = inner_w / (count as f32);
                let pill_r = if explicit_zero_radius {
                    0.0
                } else {
                    segmented_control_pill_radius()
                        .min(inner_h * 0.5)
                        .min(seg_w * 0.5)
                };

                let raw_sel = row.selected_index();
                let selected_idx =
                    (raw_sel >= 0 && (raw_sel as usize) < count).then_some(raw_sel as usize);
                let visual_slot = |idx: usize| -> usize {
                    if is_rtl { count - 1 - idx } else { idx }
                };
                let selected_vis = selected_idx.map(visual_slot);

                // Subtle vertical dividers between adjacent unselected segments.
                if count > 1 && inner_h > 8.0 {
                    let div_y0 = inset + inner_h * 0.22;
                    let div_y1 = inset + inner_h * 0.78;
                    paint
                        .set_style(PaintStyle::Stroke)
                        .set_stroke_width(1.0)
                        .set_color(to_sk_color(border_color));
                    for boundary in 1..count {
                        let touches_active = selected_vis
                            .is_some_and(|v| v == boundary || v + 1 == boundary);
                        if !touches_active {
                            let dx = inset + seg_w * (boundary as f32);
                            canvas.draw_line((dx, div_y0), (dx, div_y1), &paint);
                        }
                    }
                }

                // Elevated active selection pill.
                if let Some(vis_i) = selected_vis
                    && seg_w > 0.0
                    && inner_h > 0.0
                {
                    let px = inset + seg_w * (vis_i as f32);
                    let py = inset;
                    // Subtle elevation shadow beneath active pill.
                    let shadow_alpha = if is_dark { 56u8 } else { 28u8 };
                    paint
                        .set_style(PaintStyle::Fill)
                        .set_color(Color::from_argb(shadow_alpha, 0, 0, 0));
                    let shadow_rrect = RRect::new_rect_xy(
                        Rect::from_xywh(px, py + 1.0, seg_w, inner_h),
                        pill_r,
                        pill_r,
                    );
                    canvas.draw_rrect(shadow_rrect, &paint);

                    let pill_fill = tint.unwrap_or_else(|| segmented_control_pill_color(is_dark));
                    paint
                        .set_style(PaintStyle::Fill)
                        .set_color(to_sk_color(pill_fill));
                    let pill_rrect = RRect::new_rect_xy(
                        Rect::from_xywh(px, py, seg_w, inner_h),
                        pill_r,
                        pill_r,
                    );
                    canvas.draw_rrect(pill_rrect, &paint);
                }

                // Centered labels for each segment.
                let base_text_color = typo
                    .as_ref()
                    .filter(|t| t.is_color_explicit())
                    .map(|t| t.color())
                    .unwrap_or_else(|| segmented_control_text_color(is_dark));
                let font_size = typo
                    .as_ref()
                    .filter(|t| {
                        t.is_font_size_explicit()
                            && t.font_size().is_finite()
                            && t.font_size() > 0.0
                    })
                    .map(|t| t.font_size())
                    .unwrap_or(13.0);
                let base_weight = typo
                    .as_ref()
                    .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
                    .map(|t| t.font_weight())
                    .unwrap_or(500);

                for (i, opt) in view.iter().take(count).enumerate() {
                    if opt.label.is_empty() || seg_w <= 2.0 {
                        continue;
                    }
                    let vis_i = visual_slot(i);
                    let sx = inset + seg_w * (vis_i as f32);
                    let is_selected = selected_idx == Some(i);
                    let track_surface = segmented_control_track_color(is_dark);
                    let mut fg = if is_selected {
                        match tint {
                            Some(t) => contrasting_text_on(t, track_surface),
                            None => base_text_color,
                        }
                    } else {
                        base_text_color
                    };
                    if opt.disabled && !disabled {
                        let a = ((u16::from(fg.a()) * 45) / 100) as u8;
                        fg = fg.with_alpha(a);
                    }
                    if fg.a() == 0 {
                        continue;
                    }
                    let style = PluginTextStyle {
                        font_size,
                        font_weight: if is_selected {
                            base_weight.max(600)
                        } else {
                            base_weight
                        },
                        color: fg,
                        monospace: false,
                    };
                    let (tw, th) = target.measure_text(opt.label, style);
                    let tx = sx + ((seg_w - tw) * 0.5).max(2.0);
                    let ty = ((h - th) * 0.5).max(0.0);
                    canvas.save();
                    canvas.clip_rect(
                        Rect::from_xywh(sx + 2.0, 0.0, (seg_w - 4.0).max(0.0), h),
                        ClipOp::Intersect,
                        false,
                    );
                    target.draw_text(opt.label, tx, ty, style);
                    canvas.restore();
                }
            }
        }

        if use_disabled_layer {
            canvas.restore();
        }
        true
    }
}

/// Registers [`SegmentedControlSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(SegmentedControlSkiaSystem);
}

#[cfg(test)]
mod tests;
