//! Skia adapter for `nativeview-time-picker` (`SkiaTableSystem`).
//!
//! Paints a rounded trigger box, formatted 12-hour or 24-hour time text (formatted onto a stack
//! `[u8; 11]` buffer with zero heap allocations) or muted placeholder text, and a trailing clock
//! glyph (mirrored to the left in `Direction::Rtl`) when a [`TimePicker`] node has no visual
//! children. Uses [`PluginCanvas::is_dark_color_scheme()`] and [`TIME_PICKER_POLICY`] light/dark
//! colors, honors explicit `Visual` / `Typography` / `Layout` overrides, and provides
//! zero-allocation keyboard and pointer helpers emitting [`TimePickerEvent::Change`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_store::{Length, NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Direction, Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use nativeview_time_picker::policy::{
    time_picker_border_color, time_picker_border_width, time_picker_corner_radius,
    time_picker_disabled_alpha, time_picker_icon_color, time_picker_icon_size,
    time_picker_padding_x, time_picker_placeholder_color, time_picker_surface_color,
    time_picker_text_color,
};
use nativeview_time_picker::{
    TIME_NONE, TimePicker, TimePickerEventBufExt, clamp_time, format_display_time,
    normalize_step_seconds, shows_seconds, step_time_seconds,
};
use skia_safe::{ClipOp, Color, Paint, PaintCap, PaintStyle, RRect, Rect};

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
fn resolve_pad(len: Length, fallback: f32) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        fallback
    }
}

#[inline]
fn to_sk_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

/// Paints a crisp vector clock glyph centered at `(cx, cy)` with diameter `sz`.
fn draw_clock_glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, sz: f32, color: Rgba) {
    let radius = (sz * 0.5).max(2.0);
    let stroke_w = (sz * 0.095).clamp(1.0, 2.0);

    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(stroke_w)
        .set_stroke_cap(PaintCap::Round)
        .set_color(to_sk_color(color));

    canvas.draw_circle((cx, cy), (radius - stroke_w * 0.5).max(1.0), &paint);
    // Minute hand pointing to 12 o'clock.
    canvas.draw_line((cx, cy), (cx, cy - radius * 0.52), &paint);
    // Hour hand pointing to 3 o'clock.
    canvas.draw_line((cx, cy), (cx + radius * 0.36, cy), &paint);
}

/// Handles keyboard stepping (`ArrowUp`/`ArrowDown` by `step_seconds`, `PageUp`/`PageDown` by
/// 10 steps) and clearing (`Backspace`/`Delete` -> [`TIME_NONE`]) on `node`, appending a
/// [`nativeview_time_picker::TimePickerEvent::Change`] event to `out` when the value changes.
#[inline]
pub fn dispatch_key_down(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    key: &str,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<TimePicker>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let cur = row.value();
    if matches!(key, "Backspace" | "Delete") {
        if cur != TIME_NONE {
            out.push_time_picker_change(surface, node, timestamp, TIME_NONE);
            return true;
        }
        return false;
    }
    let delta = match key {
        "ArrowUp" => 1,
        "ArrowDown" => -1,
        "PageUp" => 10,
        "PageDown" => -10,
        _ => return false,
    };
    let step = normalize_step_seconds(row.step_seconds());
    let Some(next) = step_time_seconds(cur, row.min(), row.max(), step, delta) else {
        return false;
    };
    out.push_time_picker_change(surface, node, timestamp, next);
    true
}

/// Handles primary pointer click interaction on `node`, stepping forward by one `step_seconds`
/// increment and appending [`nativeview_time_picker::TimePickerEvent::Change`] when enabled.
#[inline]
pub fn dispatch_pointer_click(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<TimePicker>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let step = normalize_step_seconds(row.step_seconds());
    let Some(next) = step_time_seconds(row.value(), row.min(), row.max(), step, 1) else {
        return false;
    };
    out.push_time_picker_change(surface, node, timestamp, next);
    true
}

/// [`SkiaTableSystem`] plugin painting standalone [`TimePicker`] (`nv.time_picker`) controls via
/// Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct TimePickerSkiaSystem;

impl SkiaTableSystem for TimePickerSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TimePicker::slot()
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
        let Some(row) = store.try_row::<TimePicker>(node) else {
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
        let radius = vis
            .as_ref()
            .map(|v| v.border_radius())
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or_else(|| {
                if explicit_zero_radius {
                    0.0
                } else {
                    time_picker_corner_radius()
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
        let default_bg = time_picker_surface_color(is_dark);
        let default_border = time_picker_border_color(is_dark);
        let default_text = time_picker_text_color(is_dark);
        let default_placeholder = time_picker_placeholder_color(is_dark);
        let default_icon = time_picker_icon_color(is_dark);
        let tint = row.tint();

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, time_picker_disabled_alpha());
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        if !has_explicit_bg && default_bg.a() > 0 {
            paint
                .set_style(PaintStyle::Fill)
                .set_color(to_sk_color(default_bg));
            let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
            canvas.draw_rrect(rrect, &paint);
        }

        if !has_explicit_border {
            let bw = time_picker_border_width().min(w * 0.25).min(h * 0.25);
            let half = bw * 0.5;
            let inner_w = (w - bw).max(0.0);
            let inner_h = (h - bw).max(0.0);
            let inner_r = (radius - half).max(0.0);
            let border_color = tint.unwrap_or(default_border);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(bw)
                .set_color(to_sk_color(border_color));
            let stroke_rrect = RRect::new_rect_xy(
                Rect::from_xywh(half, half, inner_w, inner_h),
                inner_r,
                inner_r,
            );
            canvas.draw_rrect(stroke_rrect, &paint);
        }

        let default_pad_x = time_picker_padding_x();
        let (pad_l, pad_r) = store
            .try_row::<Layout>(node)
            .map_or((default_pad_x, default_pad_x), |l| {
                (
                    resolve_pad(l.padding_left(), default_pad_x),
                    resolve_pad(l.padding_right(), default_pad_x),
                )
            });

        let inset_l = (pad_l + exp_bw).min(w * 0.5);
        let inset_r = (pad_r + exp_bw).min(w * 0.5);
        let icon_sz = time_picker_icon_size()
            .min(h * 0.6)
            .min((w - inset_l - inset_r).max(0.0));
        let icon_gap = 6.0_f32.min(w * 0.1);
        let icon_cy = h * 0.5;
        let (icon_cx, text_left, text_right) = if is_rtl {
            let cx = inset_l + icon_sz * 0.5;
            let tl = (inset_l + icon_sz + icon_gap).min(w - inset_r);
            (cx, tl, (w - inset_r).max(tl))
        } else {
            let cx = w - inset_r - icon_sz * 0.5;
            let tr = (w - inset_r - icon_sz - icon_gap).max(inset_l);
            (cx, inset_l, tr)
        };

        if icon_sz >= 6.0 {
            let icon_color = tint.unwrap_or(default_icon);
            draw_clock_glyph(canvas, icon_cx, icon_cy, icon_sz, icon_color);
        }

        let mut disp_buf = [0u8; 11];
        let clamped_val = clamp_time(row.value(), row.min(), row.max());
        let with_secs = shows_seconds(row.step_seconds());
        let (display_text, is_placeholder) =
            match format_display_time(clamped_val, row.use_24h(), with_secs, &mut disp_buf) {
                Some(formatted) => (formatted, false),
                None => (row.placeholder(), true),
            };

        let text_w = (text_right - text_left).max(0.0);
        if !display_text.is_empty() && text_w > 0.0 {
            let fg = if is_placeholder {
                default_placeholder
            } else {
                typo.as_ref()
                    .filter(|t| t.is_color_explicit())
                    .map(|t| t.color())
                    .unwrap_or(default_text)
            };
            let font_size = typo
                .as_ref()
                .filter(|t| {
                    t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0
                })
                .map(|t| t.font_size())
                .unwrap_or(14.0);
            let font_weight = typo
                .as_ref()
                .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
                .map(|t| t.font_weight())
                .unwrap_or(400);
            if fg.a() > 0 {
                let text_style = PluginTextStyle {
                    font_size,
                    font_weight,
                    color: fg,
                    monospace: false,
                };
                let (tw, th) = target.measure_text(display_text, text_style);
                let tx = if is_rtl { text_right - tw } else { text_left };
                let ty = ((h - th) * 0.5).max(0.0);
                canvas.save();
                canvas.clip_rect(
                    Rect::from_ltrb(text_left, 0.0, text_right, h),
                    ClipOp::Intersect,
                    false,
                );
                target.draw_text(display_text, tx, ty, text_style);
                canvas.restore();
            }
        }

        if use_disabled_layer {
            canvas.restore();
        }
        true
    }
}

/// Registers [`TimePickerSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(TimePickerSkiaSystem);
}

#[cfg(test)]
mod tests;
