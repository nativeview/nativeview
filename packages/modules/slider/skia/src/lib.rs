//! Skia adapter for `nativeview-slider` (`SkiaTableSystem`).
//!
//! Paints a horizontal or vertical rounded rail, active fill segment, and circular thumb inset by
//! explicit `Layout` padding and `Visual::border_width` when a [`Slider`] node has no visual
//! children, honoring `tint`, explicit `Visual::background`, and `Interaction::disabled` without
//! double-applying explicit `Visual::opacity`. Defers (`return false`) when visual children exist.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_slider::policy::{
    slider_fill_color, slider_rail_thickness, slider_thumb_border_color, slider_thumb_color,
    slider_thumb_diameter, slider_track_color,
};
use nativeview_slider::{Slider, slider_fraction};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Interaction, Layout, Visual, has_visual_children};
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

/// [`SkiaTableSystem`] plugin painting standalone [`Slider`] (`nv.slider`) controls via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct SliderSkiaSystem;

impl SkiaTableSystem for SliderSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Slider::slot()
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
    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Interaction::slot().bit() | Layout::slot().bit())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Slider>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let exp_bw = vis
            .as_ref()
            .map(|v| v.border_width())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(0.0);
        let pts = |len: nativeview_store::Length| -> f32 {
            if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
                len.value()
            } else {
                0.0
            }
        };
        let (pl, pr, pt, pb) = store
            .try_row::<Layout>(node)
            .map_or((0.0, 0.0, 0.0, 0.0), |l| {
                (
                    pts(l.padding_left()),
                    pts(l.padding_right()),
                    pts(l.padding_top()),
                    pts(l.padding_bottom()),
                )
            });
        let ix = pl + exp_bw;
        let iy = pt + exp_bw;
        let iw = w - ix - (pr + exp_bw);
        let ih = h - iy - (pb + exp_bw);
        if !iw.is_finite() || !ih.is_finite() || iw <= 0.0 || ih <= 0.0 {
            return false;
        }

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;

        // Compositor already applies explicit `Visual::opacity() < 1.0`, so never double-dim.
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let alpha_scale = if disabled && !has_explicit_opacity {
            0.5
        } else {
            1.0
        };
        let to_color = |c: Rgba| -> Color {
            let a = (f32::from(c.a()) * alpha_scale).round() as u8;
            Color::from_argb(a, c.r(), c.g(), c.b())
        };

        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());

        let frac = slider_fraction(row.value(), row.min(), row.max());
        let vertical = row.vertical();
        let accent = row.tint().unwrap_or_else(slider_fill_color);
        let track_color = slider_track_color();
        let thumb_color = slider_thumb_color();
        let thumb_border = slider_thumb_border_color();

        let thumb_d = slider_thumb_diameter().min(iw).min(ih);
        let thumb_r = (thumb_d * 0.5).max(1.0);
        let rail_thick = slider_rail_thickness().min(thumb_d).max(1.0);
        let rail_r = rail_thick * 0.5;

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let (thumb_cx, thumb_cy) = if vertical {
            let cx = ix + iw * 0.5;
            let rail_x = cx - rail_thick * 0.5;
            let travel = (ih - thumb_d).max(0.0);
            let cy = iy + thumb_r + travel * (1.0 - frac);

            let inactive_h = (cy - iy).clamp(0.0, ih);
            if !has_explicit_bg && inactive_h > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(rail_x, iy, rail_thick, inactive_h),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, &paint);
            }

            let fill_h = ((iy + ih) - cy).clamp(0.0, ih);
            if fill_h > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(accent));
                let fill = RRect::new_rect_xy(
                    Rect::from_xywh(rail_x, cy, rail_thick, fill_h),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(fill, &paint);
            }
            (cx, cy)
        } else {
            let cy = iy + ih * 0.5;
            let rail_y = cy - rail_thick * 0.5;
            let travel = (iw - thumb_d).max(0.0);
            let cx = ix + thumb_r + travel * frac;

            let inactive_w = ((ix + iw) - cx).clamp(0.0, iw);
            if !has_explicit_bg && inactive_w > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(cx, rail_y, inactive_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, &paint);
            }

            let fill_w = (cx - ix).clamp(0.0, iw);
            if fill_w > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(accent));
                let fill = RRect::new_rect_xy(
                    Rect::from_xywh(ix, rail_y, fill_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(fill, &paint);
            }
            (cx, cy)
        };

        paint.set_style(PaintStyle::Fill).set_color(to_color(thumb_color));
        canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, &paint);

        if thumb_r > 2.0 {
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(1.0)
                .set_color(to_color(thumb_border));
            canvas.draw_circle((thumb_cx, thumb_cy), (thumb_r - 0.5).max(0.5), &paint);
        }

        true
    }
}

/// Registers [`SliderSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(SliderSkiaSystem);
}

#[cfg(test)]
mod tests;
