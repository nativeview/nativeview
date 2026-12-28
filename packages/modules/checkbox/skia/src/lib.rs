//! Skia adapter for `nativeview-checkbox` (`SkiaTableSystem`).
//!
//! Paints a rounded checkbox with a checkmark (`Checked`) or horizontal dash (`Indeterminate`)
//! inset by explicit `Layout` padding and `Visual::border_width` when a [`Checkbox`] node has no
//! visual children, honoring `tint`, explicit `Visual::background` / `Visual::border_radius`, and
//! `Interaction::disabled` without double-applying explicit `Visual::opacity`. Defers
//! (`return false`) when visual children exist.
//!
//! Repaints whenever the node's `Visual`, `Interaction`, or `Layout` row changes.
//!
//! ## Registration
//!
//! ```rust
//! let mut skia = nativeview_backend_skia::SkiaBackend::new();
//! nativeview_checkbox_skia::register(skia.table_registry_mut());
//! ```

#![warn(missing_docs)]

use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_checkbox::policy::{
    checkbox_accent_color, checkbox_border_color, checkbox_border_width, checkbox_check_color,
    checkbox_corner_radius, checkbox_fill_color,
};
use nativeview_checkbox::{Checkbox, CheckboxState};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Interaction, Layout, Overflow, Visibility, Visual, has_visual_children,
};
use skia_safe::{Color, Paint, PaintCap, PaintStyle, RRect, Rect};

/// [`SkiaTableSystem`] plugin painting standalone [`Checkbox`] (`nv.checkbox`) nodes via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct CheckboxSkiaSystem;

impl CompositorTableSystem for CheckboxSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Checkbox::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet::of([Visual::slot(), Interaction::slot(), Layout::slot()])
    }
}

impl SkiaTableSystem for CheckboxSkiaSystem {
    #[inline]
    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Checkbox>(node) else {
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

        let box_sz = iw.min(ih);
        let ox = ix + (iw - box_sz) * 0.5;
        let oy = iy + (ih - box_sz) * 0.5;

        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = exp_bw > 0.0;
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);

        let keep_zero_radius = vis.as_ref().is_some_and(|v| {
            let untouched_visual = !has_explicit_bg
                && !has_explicit_border
                && !has_explicit_opacity
                && v.z_index().is_none()
                && v.box_shadows().is_none()
                && v.outline_width() <= 0.0
                && v.visibility() == Visibility::Inherit
                && v.overflow_x() == Overflow::Visible
                && v.overflow_y() == Overflow::Visible;
            v.border_radius() == 0.0 && untouched_visual
        });
        let radius = vis
            .as_ref()
            .map(|v| v.border_radius())
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or_else(|| if keep_zero_radius { 0.0 } else { checkbox_corner_radius() })
            .min(box_sz * 0.5);

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;

        // Compositor already applies explicit `Visual::opacity() < 1.0`, so isolate disabled
        // dimming into one offscreen alpha layer to prevent checkmark elbow double-blending.
        let use_disabled_layer = disabled && !has_explicit_opacity;
        let to_color = |c: Rgba| Color::from_argb(c.a(), c.r(), c.g(), c.b());

        let state = row.state();
        let active = !matches!(state, CheckboxState::Unchecked);
        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, 0.5);
        }
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        if active {
            if !has_explicit_bg {
                let fill = row.tint().unwrap_or_else(checkbox_accent_color);
                paint.set_style(PaintStyle::Fill).set_color(to_color(fill));
                let rrect =
                    RRect::new_rect_xy(Rect::from_xywh(ox, oy, box_sz, box_sz), radius, radius);
                canvas.draw_rrect(rrect, &paint);
            }

            if box_sz >= 4.0 {
                let stroke_w = (box_sz * 0.12).min(3.0).min(box_sz * 0.25);
                paint
                    .set_style(PaintStyle::Stroke)
                    .set_stroke_width(stroke_w)
                    .set_stroke_cap(PaintCap::Round)
                    .set_color(to_color(checkbox_check_color()));

                if state.is_checked() {
                    let p0 = (ox + box_sz * 0.24, oy + box_sz * 0.52);
                    let p1 = (ox + box_sz * 0.43, oy + box_sz * 0.72);
                    let p2 = (ox + box_sz * 0.77, oy + box_sz * 0.30);
                    canvas.draw_line(p0, p1, &paint);
                    canvas.draw_line(p1, p2, &paint);
                } else {
                    let mid_y = oy + box_sz * 0.5;
                    canvas.draw_line((ox + box_sz * 0.25, mid_y), (ox + box_sz * 0.75, mid_y), &paint);
                }
            }
        } else {
            if !has_explicit_bg {
                let bg = checkbox_fill_color();
                if bg.a() > 0 {
                    paint.set_style(PaintStyle::Fill).set_color(to_color(bg));
                    let rrect = RRect::new_rect_xy(
                        Rect::from_xywh(ox, oy, box_sz, box_sz),
                        radius,
                        radius,
                    );
                    canvas.draw_rrect(rrect, &paint);
                }
            }
            if !has_explicit_border {
                let bw = checkbox_border_width().min(box_sz * 0.25);
                let half = bw * 0.5;
                let inner_sz = (box_sz - bw).max(0.0);
                let inner_r = (radius - half).max(0.0);
                paint
                    .set_style(PaintStyle::Stroke)
                    .set_stroke_width(bw)
                    .set_color(to_color(checkbox_border_color()));
                let stroke_rrect = RRect::new_rect_xy(
                    Rect::from_xywh(ox + half, oy + half, inner_sz, inner_sz),
                    inner_r,
                    inner_r,
                );
                canvas.draw_rrect(stroke_rrect, &paint);
            }
        }

        if use_disabled_layer {
            canvas.restore();
        }

        true
    }
}

/// Registers [`CheckboxSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(CheckboxSkiaSystem);
}

#[cfg(test)]
mod tests;
