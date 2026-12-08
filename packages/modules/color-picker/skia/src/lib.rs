//! Skia adapter for `nativeview-color-picker` (`SkiaTableSystem`).
//!
//! Paints a rounded color swatch with an alpha checkerboard underlay when `alpha < 255`, fill
//! rect, border, optional monospace hex label when width `>= 100px`, dark-mode contrast, and
//! disabled dimming when a [`ColorPicker`] node has no visual children. Also provides
//! zero-allocation keyboard and pointer dispatch helpers emitting
//! [`nativeview_color_picker::ColorPickerEvent::Change`] and `Commit`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_color_picker::policy::{
    color_picker_border_color, color_picker_border_width, color_picker_checker_dark_color,
    color_picker_checker_light_color, color_picker_checker_size, color_picker_corner_radius,
    color_picker_disabled_alpha, color_picker_surface_color, color_picker_text_color,
};
use nativeview_color_picker::{
    ColorPicker, ColorPickerEventBufExt, format_hex_rgb, format_hex_rgba, normalize_color_alpha,
    nudge_color_hue,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Direction, Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use skia_safe::{ClipOp, Color, Paint, PaintStyle, RRect, Rect};

/// Minimum node width in logical px required to paint the inline hex readout alongside the swatch.
pub const HEX_LABEL_MIN_WIDTH_PX: f32 = 100.0;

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

/// Maximum number of checkerboard tiles drawn per swatch to avoid pathological CPU loops on
/// huge surfaces.
const MAX_CHECKER_TILES: f32 = 1024.0;

/// Paints an alternating checkerboard grid clipped to `rect` (`zero heap allocations`).
fn draw_checkerboard(
    canvas: &skia_safe::Canvas,
    rect: Rect,
    radius: f32,
    tile: f32,
    light: Rgba,
    dark: Rgba,
) {
    let w = rect.width().max(0.0);
    let h = rect.height().max(0.0);
    let mut tile = tile.max(2.0);
    if w > 0.0 && h > 0.0 && (w / tile).ceil() * (h / tile).ceil() > MAX_CHECKER_TILES {
        tile = tile.max(((w * h) / MAX_CHECKER_TILES).sqrt().ceil());
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(false);
    paint.set_style(PaintStyle::Fill);

    canvas.save();
    let clip = RRect::new_rect_xy(rect, radius, radius);
    canvas.clip_rrect(clip, ClipOp::Intersect, true);

    paint.set_color(to_sk_color(light));
    canvas.draw_rect(rect, &paint);

    paint.set_color(to_sk_color(dark));
    let cols = ((w / tile).ceil() as i32).max(0);
    let rows = ((h / tile).ceil() as i32).max(0);
    for r in 0..rows {
        let y = rect.top + (r as f32) * tile;
        for c in 0..cols {
            if ((r + c) & 1) == 1 {
                let x = rect.left + (c as f32) * tile;
                canvas.draw_rect(Rect::from_xywh(x, y, tile, tile), &paint);
            }
        }
    }
    canvas.restore();
}

/// Computes the next color for a keyboard interaction (`Enter`/`Space` advances hue by `+30°`,
/// `ArrowRight`/`ArrowUp` by `+15°`, `ArrowLeft`/`ArrowDown` by `-15°`), returning `None` for
/// unhandled keys.
#[inline]
pub fn resolve_color_picker_key(
    key: &str,
    current: Rgba,
    supports_alpha: bool,
) -> Option<Rgba> {
    let delta = match key {
        "Enter" | " " => 30.0,
        "ArrowRight" | "ArrowUp" => 15.0,
        "ArrowLeft" | "ArrowDown" => -15.0,
        _ => return None,
    };
    Some(nudge_color_hue(current, delta, supports_alpha))
}

/// Handles keyboard interaction on `node`, appending `ColorPickerEvent::Change` and `Commit` to
/// `out` when enabled and `key` is handled.
#[inline]
pub fn dispatch_key_down(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    key: &str,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<ColorPicker>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let Some(next) = resolve_color_picker_key(key, row.value(), row.supports_alpha()) else {
        return false;
    };
    out.push_color_picker_change(surface, node, timestamp, next);
    out.push_color_picker_commit(surface, node, timestamp, next);
    true
}

/// Handles primary pointer click interaction on `node`, nudging hue and appending
/// `ColorPickerEvent::Change` and `Commit` to `out` when enabled.
#[inline]
pub fn dispatch_pointer_click(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<ColorPicker>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let next = nudge_color_hue(row.value(), 30.0, row.supports_alpha());
    out.push_color_picker_change(surface, node, timestamp, next);
    out.push_color_picker_commit(surface, node, timestamp, next);
    true
}

/// [`SkiaTableSystem`] plugin painting standalone [`ColorPicker`] (`nv.color_picker`) controls via
/// Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ColorPickerSkiaSystem;

impl SkiaTableSystem for ColorPickerSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ColorPicker::slot()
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
        let Some(row) = store.try_row::<ColorPicker>(node) else {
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
                    color_picker_corner_radius()
                }
            })
            .min(h * 0.5)
            .min(w * 0.5);

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let use_disabled_layer = disabled && !has_explicit_opacity;
        let is_dark = target.is_dark_color_scheme();
        let is_rtl = is_effective_rtl(store, node).unwrap_or_else(|| target.is_rtl());
        let supports_alpha = row.supports_alpha();
        let value = normalize_color_alpha(row.value(), supports_alpha);
        let tint = row.tint();

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, color_picker_disabled_alpha());
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        // 1. Control surface frame.
        if !has_explicit_bg {
            let surf = color_picker_surface_color(is_dark);
            if surf.a() > 0 {
                paint.set_style(PaintStyle::Fill).set_color(to_sk_color(surf));
                let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
                canvas.draw_rrect(rrect, &paint);
            }
        }

        // 2. Outer border.
        let bw = if has_explicit_border {
            exp_bw
        } else {
            color_picker_border_width().min(w * 0.25).min(h * 0.25)
        };
        if !has_explicit_border && bw > 0.0 {
            let half = bw * 0.5;
            let inner_r = (radius - half).max(0.0);
            let border_color = tint.unwrap_or_else(|| color_picker_border_color(is_dark));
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

        // 3. Swatch rectangle (full inset when compact; side square + hex text when width >= 100px).
        let show_hex = w >= HEX_LABEL_MIN_WIDTH_PX;
        let pad = (3.0 + bw).min(w * 0.2).min(h * 0.2);
        let inner_h = (h - pad * 2.0).max(0.0);
        let swatch_rect = if show_hex {
            let sw = inner_h.clamp(16.0, 32.0).min((w - pad * 2.0).max(0.0));
            let sy = (h - sw) * 0.5;
            let sx = if is_rtl { w - pad - sw } else { pad };
            Rect::from_xywh(sx, sy, sw, sw)
        } else {
            Rect::from_xywh(pad, pad, (w - pad * 2.0).max(0.0), inner_h)
        };

        let swatch_r = if explicit_zero_radius {
            0.0
        } else {
            (radius - 2.0)
                .max(2.0)
                .min(swatch_rect.width() * 0.5)
                .min(swatch_rect.height() * 0.5)
        };

        if swatch_rect.width() > 0.0 && swatch_rect.height() > 0.0 {
            if value.a() < 255 {
                draw_checkerboard(
                    canvas,
                    swatch_rect,
                    swatch_r,
                    color_picker_checker_size(),
                    color_picker_checker_light_color(is_dark),
                    color_picker_checker_dark_color(is_dark),
                );
            }
            if value.a() > 0 {
                paint.set_style(PaintStyle::Fill).set_color(to_sk_color(value));
                let rrect = RRect::new_rect_xy(swatch_rect, swatch_r, swatch_r);
                canvas.draw_rrect(rrect, &paint);
            }
            // Subtle inner outline so white/light swatches remain distinct on light surfaces.
            let inner_border = color_picker_border_color(is_dark).with_alpha(120);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(1.0)
                .set_color(to_sk_color(inner_border));
            let inset_rect = Rect::from_xywh(
                swatch_rect.left + 0.5,
                swatch_rect.top + 0.5,
                (swatch_rect.width() - 1.0).max(0.0),
                (swatch_rect.height() - 1.0).max(0.0),
            );
            canvas.draw_rrect(
                RRect::new_rect_xy(inset_rect, (swatch_r - 0.5).max(0.0), (swatch_r - 0.5).max(0.0)),
                &paint,
            );
        }

        // 4. Optional monospace hex readout when width >= 100px (zero-alloc stack formatting).
        if show_hex {
            let mut rgb_buf = [0u8; 7];
            let mut rgba_buf = [0u8; 9];
            let hex_str = if supports_alpha && value.a() < 255 {
                format_hex_rgba(value, &mut rgba_buf)
            } else {
                format_hex_rgb(value, &mut rgb_buf)
            };
            let gap = 8.0;
            let (text_left, text_right) = if is_rtl {
                (pad, (swatch_rect.left - gap).max(pad))
            } else {
                ((swatch_rect.right + gap).min(w - pad), (w - pad).max(pad))
            };
            let text_w = (text_right - text_left).max(0.0);
            if text_w > 0.0 {
                let fg = typo
                    .as_ref()
                    .filter(|t| t.is_color_explicit())
                    .map(|t| t.color())
                    .unwrap_or_else(|| color_picker_text_color(is_dark));
                let font_size = typo
                    .as_ref()
                    .filter(|t| {
                        t.is_font_size_explicit()
                            && t.font_size().is_finite()
                            && t.font_size() > 0.0
                    })
                    .map(|t| t.font_size())
                    .unwrap_or(12.0);
                let font_weight = typo
                    .as_ref()
                    .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
                    .map(|t| t.font_weight())
                    .unwrap_or(500);
                if fg.a() > 0 {
                    let style = PluginTextStyle {
                        font_size,
                        font_weight,
                        color: fg,
                        monospace: true,
                    };
                    let (tw, th) = target.measure_text(hex_str, style);
                    let tx = if is_rtl { text_right - tw } else { text_left };
                    let ty = ((h - th) * 0.5).max(0.0);
                    canvas.save();
                    canvas.clip_rect(
                        Rect::from_ltrb(text_left, 0.0, text_right, h),
                        ClipOp::Intersect,
                        false,
                    );
                    target.draw_text(hex_str, tx, ty, style);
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

/// Registers [`ColorPickerSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(ColorPickerSkiaSystem);
}

#[cfg(test)]
mod tests;
