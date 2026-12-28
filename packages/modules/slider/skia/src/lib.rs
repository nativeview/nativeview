//! Skia adapter for `nativeview-slider` (`SkiaTableSystem`).
//!
//! Paints standalone [`Slider`] (`nv.slider`) nodes when no visual children exist:
//! - `SliderStyle::Default`: horizontal (LTR or RTL) or vertical rounded rail, active fill
//!   segment (unidirectional or bidirectional around `neutral_value`), optional tick dots
//!   (`tick_count >= 2`), and circular thumb.
//! - `SliderStyle::Fluid`: thumbless rounded capsule track using `slider_fluid_rest_thickness()`
//!   (or `slider_fluid_expanded_thickness()` when pressed/active), smoothly clipped active fill
//!   (supporting `neutral_value` bidirectional fill + subtle neutral marker), and optional tick
//!   dots.
//!
//! Honors `tint`, `Layout::direction` RTL mirroring, `Visual::color_scheme` dark mode, explicit
//! `Layout` padding + `Visual::border_width`, explicit `Visual::background`, and
//! `Interaction::disabled` via a single `save_layer_alpha_f` pass without double-applying explicit
//! `Visual::opacity`. Defers (`return false`) when visual children exist.
//!
//! Repaints whenever the node's `Visual`, `Interaction`, `Layout`, or `Accessibility` row changes.
//!
//! ## Registration
//!
//! ```rust
//! let mut skia = nativeview_backend_skia::SkiaBackend::new();
//! nativeview_slider_skia::register(skia.table_registry_mut());
//! ```

#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_slider::policy::{
    slider_dark_thumb_border_color, slider_dark_track_color, slider_fill_color,
    slider_fluid_expanded_thickness, slider_fluid_rest_thickness, slider_max_rendered_ticks,
    slider_rail_thickness, slider_thumb_border_color, slider_thumb_color, slider_thumb_diameter,
    slider_tick_diameter, slider_track_color,
};
use nativeview_slider::{
    Slider, SliderStyle, slider_fill_span, slider_fraction, slider_neutral_fraction,
    slider_tick_fraction,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Accessibility, AriaTriState, Interaction, Layout, Visual, has_visual_children, is_node_rtl,
};
use skia_safe::{Canvas, ClipOp, Color, Paint, PaintStyle, RRect, Rect};

/// [`SkiaTableSystem`] plugin painting standalone [`Slider`] (`nv.slider`) controls via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct SliderSkiaSystem;

#[inline]
fn to_sk_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

struct SliderPaintContext {
    ix: f32,
    iy: f32,
    iw: f32,
    ih: f32,
    frac: f32,
    neutral_frac: Option<f32>,
    fill_start: f32,
    fill_end: f32,
    tick_count: u16,
    vertical: bool,
    is_rtl: bool,
    is_dark: bool,
    is_pressed: bool,
    accent: Rgba,
    track_color: Rgba,
}

impl SliderPaintContext {
    #[inline]
    fn tick_colors(&self) -> (Color, Color) {
        let inactive = if self.is_dark {
            Rgba::new(0x94, 0xA3, 0xB8, 0xB0)
        } else {
            Rgba::new(0x64, 0x74, 0x8B, 0xB0)
        };
        let active = Rgba::new(0xFF, 0xFF, 0xFF, 0xCC);
        (to_sk_color(inactive), to_sk_color(active))
    }

    #[inline]
    fn neutral_marker_color(&self) -> Color {
        let c = if self.is_dark {
            Rgba::new(0xCB, 0xD5, 0xE1, 0xCC)
        } else {
            Rgba::new(0x47, 0x55, 0x69, 0xB0)
        };
        to_sk_color(c)
    }
}

fn paint_fluid(canvas: &Canvas, paint: &mut Paint, c: &SliderPaintContext) {
    let cross_avail = if c.vertical { c.iw } else { c.ih };
    let target_thick = if c.is_pressed {
        slider_fluid_expanded_thickness()
    } else {
        slider_fluid_rest_thickness()
    };
    let thick = target_thick.min(cross_avail);
    if thick <= 0.0 {
        return;
    }
    let radius = thick * 0.5;
    let capsule_rect = if c.vertical {
        Rect::from_xywh(c.ix + (c.iw - thick) * 0.5, c.iy, thick, c.ih)
    } else {
        Rect::from_xywh(c.ix, c.iy + (c.ih - thick) * 0.5, c.iw, thick)
    };
    let capsule = RRect::new_rect_xy(capsule_rect, radius, radius);

    paint
        .set_style(PaintStyle::Fill)
        .set_color(to_sk_color(c.track_color));
    canvas.draw_rrect(capsule, paint);

    canvas.save();
    canvas.clip_rrect(capsule, ClipOp::Intersect, true);

    if c.fill_end > c.fill_start {
        let span = c.fill_end - c.fill_start;
        let fill_rect = if c.vertical {
            Rect::from_xywh(
                capsule_rect.left,
                c.iy + c.ih * (1.0 - c.fill_end),
                thick,
                c.ih * span,
            )
        } else if c.is_rtl {
            Rect::from_xywh(
                c.ix + c.iw * (1.0 - c.fill_end),
                capsule_rect.top,
                c.iw * span,
                thick,
            )
        } else {
            Rect::from_xywh(
                c.ix + c.iw * c.fill_start,
                capsule_rect.top,
                c.iw * span,
                thick,
            )
        };
        paint
            .set_style(PaintStyle::Fill)
            .set_color(to_sk_color(c.accent));
        canvas.draw_rect(fill_rect, paint);
    }

    if c.tick_count >= 2 {
        let tick_r = (slider_tick_diameter() * 0.5).min(radius * 0.85);
        if tick_r > 0.0 {
            let (inactive_col, active_col) = c.tick_colors();
            paint.set_style(PaintStyle::Fill);
            let count = c.tick_count.min(slider_max_rendered_ticks());
            for i in 0..count {
                let tf = slider_tick_fraction(i, count);
                let on_active =
                    c.fill_end > c.fill_start && tf >= c.fill_start - 1e-4 && tf <= c.fill_end + 1e-4;
                paint.set_color(if on_active { active_col } else { inactive_col });
                let (tx, ty) = if c.vertical {
                    let travel = (c.ih - thick).max(0.0);
                    (c.ix + c.iw * 0.5, c.iy + radius + travel * (1.0 - tf))
                } else {
                    let travel = (c.iw - thick).max(0.0);
                    let x = if c.is_rtl {
                        c.ix + c.iw - radius - travel * tf
                    } else {
                        c.ix + radius + travel * tf
                    };
                    (x, c.iy + c.ih * 0.5)
                };
                canvas.draw_circle((tx, ty), tick_r, paint);
            }
        }
    }

    if let Some(nf) = c.neutral_frac {
        let marker_w = 2.0f32.min(thick);
        paint
            .set_style(PaintStyle::Fill)
            .set_color(c.neutral_marker_color());
        let marker_rect = if c.vertical {
            let my = c.iy + c.ih * (1.0 - nf);
            Rect::from_xywh(capsule_rect.left, my - marker_w * 0.5, thick, marker_w)
        } else {
            let mx = if c.is_rtl {
                c.ix + c.iw * (1.0 - nf)
            } else {
                c.ix + c.iw * nf
            };
            Rect::from_xywh(mx - marker_w * 0.5, capsule_rect.top, marker_w, thick)
        };
        canvas.draw_rect(marker_rect, paint);
    }

    canvas.restore();
}

fn paint_default(canvas: &Canvas, paint: &mut Paint, c: &SliderPaintContext) {
    let thumb_color = slider_thumb_color();
    let thumb_border = if c.is_dark {
        slider_dark_thumb_border_color()
    } else {
        slider_thumb_border_color()
    };

    let thumb_d = slider_thumb_diameter().min(c.iw).min(c.ih);
    let thumb_r = thumb_d * 0.5;
    let rail_thick = slider_rail_thickness().min(thumb_d);
    let rail_r = rail_thick * 0.5;

    let (thumb_cx, thumb_cy) = if c.vertical {
        let cx = c.ix + c.iw * 0.5;
        let rail_x = cx - rail_thick * 0.5;
        let rail_top = c.iy + thumb_r;
        let rail_bottom = (c.iy + c.ih - thumb_r).max(rail_top);
        let travel = rail_bottom - rail_top;
        let cy = rail_top + travel * (1.0 - c.frac);

        if let Some(nf) = c.neutral_frac {
            if travel > 0.0 && rail_thick > 0.0 {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.track_color));
                canvas.draw_rrect(
                    RRect::new_rect_xy(
                        Rect::from_xywh(rail_x, rail_top, rail_thick, travel),
                        rail_r,
                        rail_r,
                    ),
                    paint,
                );
                let span = c.fill_end - c.fill_start;
                if span > 0.0 {
                    let y0 = rail_top + travel * (1.0 - c.fill_end);
                    paint
                        .set_style(PaintStyle::Fill)
                        .set_color(to_sk_color(c.accent));
                    canvas.draw_rrect(
                        RRect::new_rect_xy(
                            Rect::from_xywh(rail_x, y0, rail_thick, travel * span),
                            rail_r,
                            rail_r,
                        ),
                        paint,
                    );
                }
                let marker_h = 2.0f32.min(rail_thick);
                let marker_w = (rail_thick + 4.0).min(thumb_d);
                let my = rail_top + travel * (1.0 - nf);
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(c.neutral_marker_color());
                canvas.draw_rrect(
                    RRect::new_rect_xy(
                        Rect::from_xywh(cx - marker_w * 0.5, my - marker_h * 0.5, marker_w, marker_h),
                        1.0,
                        1.0,
                    ),
                    paint,
                );
            }
        } else {
            let inactive_h = (cy - rail_top).max(0.0);
            if inactive_h > 0.0 && rail_thick > 0.0 {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(rail_x, rail_top, rail_thick, inactive_h),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, paint);
            }

            let fill_h = (rail_bottom - cy).max(0.0);
            if fill_h > 0.0 && rail_thick > 0.0 {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.accent));
                let fill = RRect::new_rect_xy(
                    Rect::from_xywh(rail_x, cy, rail_thick, fill_h),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(fill, paint);
            }
        }

        if c.tick_count >= 2 && travel > 0.0 {
            let tick_r = (slider_tick_diameter() * 0.5).min(rail_r.max(1.5));
            let (inactive_col, active_col) = c.tick_colors();
            paint.set_style(PaintStyle::Fill);
            let count = c.tick_count.min(slider_max_rendered_ticks());
            for i in 0..count {
                let tf = slider_tick_fraction(i, count);
                let on_active =
                    c.fill_end > c.fill_start && tf >= c.fill_start - 1e-4 && tf <= c.fill_end + 1e-4;
                paint.set_color(if on_active { active_col } else { inactive_col });
                canvas.draw_circle((cx, rail_top + travel * (1.0 - tf)), tick_r, paint);
            }
        }
        (cx, cy)
    } else {
        let cy = c.iy + c.ih * 0.5;
        let rail_y = cy - rail_thick * 0.5;
        let rail_left = c.ix + thumb_r;
        let rail_right = (c.ix + c.iw - thumb_r).max(rail_left);
        let travel = rail_right - rail_left;
        let cx = if c.is_rtl {
            rail_right - travel * c.frac
        } else {
            rail_left + travel * c.frac
        };

        if let Some(nf) = c.neutral_frac {
            if travel > 0.0 && rail_thick > 0.0 {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.track_color));
                canvas.draw_rrect(
                    RRect::new_rect_xy(
                        Rect::from_xywh(rail_left, rail_y, travel, rail_thick),
                        rail_r,
                        rail_r,
                    ),
                    paint,
                );
                let span = c.fill_end - c.fill_start;
                if span > 0.0 {
                    let x0 = if c.is_rtl {
                        rail_left + travel * (1.0 - c.fill_end)
                    } else {
                        rail_left + travel * c.fill_start
                    };
                    paint
                        .set_style(PaintStyle::Fill)
                        .set_color(to_sk_color(c.accent));
                    canvas.draw_rrect(
                        RRect::new_rect_xy(
                            Rect::from_xywh(x0, rail_y, travel * span, rail_thick),
                            rail_r,
                            rail_r,
                        ),
                        paint,
                    );
                }
                let marker_w = 2.0f32.min(rail_thick);
                let marker_h = (rail_thick + 4.0).min(thumb_d);
                let mx = if c.is_rtl {
                    rail_right - travel * nf
                } else {
                    rail_left + travel * nf
                };
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(c.neutral_marker_color());
                canvas.draw_rrect(
                    RRect::new_rect_xy(
                        Rect::from_xywh(mx - marker_w * 0.5, cy - marker_h * 0.5, marker_w, marker_h),
                        1.0,
                        1.0,
                    ),
                    paint,
                );
            }
        } else {
            let (inactive_x, inactive_w, fill_x, fill_w) = if c.is_rtl {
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
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.track_color));
                let rail = RRect::new_rect_xy(
                    Rect::from_xywh(inactive_x, rail_y, inactive_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(rail, paint);
            }

            if fill_w > 0.0 && rail_thick > 0.0 {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_sk_color(c.accent));
                let fill = RRect::new_rect_xy(
                    Rect::from_xywh(fill_x, rail_y, fill_w, rail_thick),
                    rail_r,
                    rail_r,
                );
                canvas.draw_rrect(fill, paint);
            }
        }

        if c.tick_count >= 2 && travel > 0.0 {
            let tick_r = (slider_tick_diameter() * 0.5).min(rail_r.max(1.5));
            let (inactive_col, active_col) = c.tick_colors();
            paint.set_style(PaintStyle::Fill);
            let count = c.tick_count.min(slider_max_rendered_ticks());
            for i in 0..count {
                let tf = slider_tick_fraction(i, count);
                let on_active =
                    c.fill_end > c.fill_start && tf >= c.fill_start - 1e-4 && tf <= c.fill_end + 1e-4;
                paint.set_color(if on_active { active_col } else { inactive_col });
                let tx = if c.is_rtl {
                    rail_right - travel * tf
                } else {
                    rail_left + travel * tf
                };
                canvas.draw_circle((tx, cy), tick_r, paint);
            }
        }
        (cx, cy)
    };

    if thumb_r > 0.0 {
        paint
            .set_style(PaintStyle::Fill)
            .set_color(to_sk_color(thumb_color));
        canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, paint);

        if thumb_r > 2.0 {
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(1.0)
                .set_color(to_sk_color(thumb_border));
            canvas.draw_circle((thumb_cx, thumb_cy), (thumb_r - 0.5).max(0.5), paint);
        }
    }
}

impl nativeview_backend_skia::CompositorTableSystem for SliderSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Slider::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet::of([
            Visual::slot(),
            Interaction::slot(),
            Layout::slot(),
            Accessibility::slot(),
        ])
    }
}

impl SkiaTableSystem for SliderSkiaSystem {
    #[inline]
    fn composites_src_over(&self) -> bool {
        true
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

        let frac = slider_fraction(row.value(), row.min(), row.max());
        let neutral_frac = slider_neutral_fraction(row.neutral_value(), row.min(), row.max());
        let (fill_start, fill_end) = slider_fill_span(frac, neutral_frac);
        let vertical = row.vertical();
        let is_rtl = !vertical && (target.is_rtl() || is_node_rtl(store, node));
        let is_dark = target.is_dark_color_scheme();
        let is_pressed = store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.pressed() == Some(AriaTriState::True));
        let accent = row.tint().unwrap_or_else(slider_fill_color);
        let track_color = if is_dark {
            slider_dark_track_color()
        } else {
            slider_track_color()
        };

        let ctx = SliderPaintContext {
            ix,
            iy,
            iw,
            ih,
            frac,
            neutral_frac,
            fill_start,
            fill_end,
            tick_count: row.tick_count(),
            vertical,
            is_rtl,
            is_dark,
            is_pressed,
            accent,
            track_color,
        };

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, 0.5);
        }
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        match row.style() {
            SliderStyle::Fluid => paint_fluid(canvas, &mut paint, &ctx),
            SliderStyle::Default => paint_default(canvas, &mut paint, &ctx),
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
