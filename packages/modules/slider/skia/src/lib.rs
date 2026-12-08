//! Skia adapter for `nativeview-slider` (`SkiaTableSystem`).
//!
//! Paints a horizontal (LTR or RTL) or vertical rounded rail, active fill segment, and circular
//! thumb inset by explicit `Layout` padding and `Visual::border_width` when a [`Slider`] node has
//! no visual children, honoring `tint`, `Layout::direction` RTL mirroring, explicit
//! `Visual::background`, and `Interaction::disabled` via a single `save_layer_alpha_f` pass
//! without double-applying explicit `Visual::opacity`. Defers (`return false`) when visual
//! children exist.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_slider::policy::{
    slider_fill_color, slider_rail_thickness, slider_thumb_border_color, slider_thumb_color,
    slider_thumb_diameter, slider_track_color,
};
use nativeview_slider::{Slider, slider_fraction};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Direction, Interaction, Layout, Visual, has_visual_children};
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

/// Resolves whether `node` has effective RTL direction from its own or ancestor `Layout::direction`.
#[inline]
fn is_effective_rtl(store: &NodeStore, mut node: NodeId) -> bool {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return true,
                Direction::Ltr => return false,
                Direction::Inherit => {}
            }
        }
        let Some(parent) = store.parent(node) else {
            return false;
        };
        if parent == node {
            return false;
        }
        node = parent;
    }
}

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

        // Compositor already applies explicit `Visual::opacity() < 1.0`, so isolate disabled
        // dimming into a single offscreen alpha layer so overlapping rail/thumb alpha stays uniform.
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let use_disabled_layer = disabled && !has_explicit_opacity;
        let to_color = |c: Rgba| Color::from_argb(c.a(), c.r(), c.g(), c.b());

        let frac = slider_fraction(row.value(), row.min(), row.max());
        let vertical = row.vertical();
        let is_rtl = !vertical && is_effective_rtl(store, node);
        let is_dark = target.is_dark_color_scheme();
        let accent = row.tint().unwrap_or_else(slider_fill_color);
        let track_color = if is_dark { Rgba::rgb(0x33, 0x41, 0x55) } else { slider_track_color() };
        let thumb_color = slider_thumb_color();
        let thumb_border = if is_dark { Rgba::rgb(0x47, 0x55, 0x69) } else { slider_thumb_border_color() };

        let thumb_d = slider_thumb_diameter().min(iw).min(ih);
        let thumb_r = thumb_d * 0.5;
        let rail_thick = slider_rail_thickness().min(thumb_d);
        let rail_r = rail_thick * 0.5;

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, 0.5);
        }
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let (thumb_cx, thumb_cy) = if vertical {
            let cx = ix + iw * 0.5;
            let rail_x = cx - rail_thick * 0.5;
            let rail_top = iy + thumb_r;
            let rail_bottom = (iy + ih - thumb_r).max(rail_top);
            let travel = rail_bottom - rail_top;
            let cy = rail_top + travel * (1.0 - frac);

            let inactive_h = (cy - rail_top).max(0.0);
            if inactive_h > 0.0 && rail_thick > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(rail_x, rail_top, rail_thick, inactive_h),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, &paint);
            }

            let fill_h = (rail_bottom - cy).max(0.0);
            if fill_h > 0.0 && rail_thick > 0.0 {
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
            let rail_left = ix + thumb_r;
            let rail_right = (ix + iw - thumb_r).max(rail_left);
            let travel = rail_right - rail_left;
            let cx = if is_rtl {
                rail_right - travel * frac
            } else {
                rail_left + travel * frac
            };

            let (inactive_x, inactive_w, fill_x, fill_w) = if is_rtl {
                (
                    rail_left,
                    (cx - rail_left).max(0.0),
                    cx,
                    (rail_right - cx).max(0.0),
                )
            } else {
                (
                    cx,
                    (rail_right - cx).max(0.0),
                    rail_left,
                    (cx - rail_left).max(0.0),
                )
            };

            if inactive_w > 0.0 && rail_thick > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(inactive_x, rail_y, inactive_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, &paint);
            }

            if fill_w > 0.0 && rail_thick > 0.0 {
                paint.set_style(PaintStyle::Fill).set_color(to_color(accent));
                let fill = RRect::new_rect_xy(
                    Rect::from_xywh(fill_x, rail_y, fill_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(fill, &paint);
            }
            (cx, cy)
        };

        if thumb_r > 0.0 {
            paint.set_style(PaintStyle::Fill).set_color(to_color(thumb_color));
            canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, &paint);

            if thumb_r > 2.0 {
                paint
                    .set_style(PaintStyle::Stroke)
                    .set_stroke_width(1.0)
                    .set_color(to_color(thumb_border));
                canvas.draw_circle((thumb_cx, thumb_cy), (thumb_r - 0.5).max(0.5), &paint);
            }
        }

        if use_disabled_layer {
            canvas.restore();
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
