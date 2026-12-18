//! Skia adapter for `nativeview-toggle` (`SkiaTableSystem`).
//!
//! Paints a rounded capsule track + circular thumb inset by explicit `Layout` padding and
//! `Visual::border_width` when a [`Toggle`] node has no visual children, honoring
//! `Interaction::disabled` without double-applying explicit `Visual::opacity`, and defers
//! (`return false`) when visual children exist so `nativeview-ui::Switch` renders its own
//! track/thumb children cleanly.
//!
//! ## Registration
//!
//! ```rust
//! let mut skia = nativeview_backend_skia::SkiaBackend::new();
//! nativeview_toggle_skia::register(skia.table_registry_mut());
//! ```

#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_store::{Length, NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Interaction, Layout, Visual, has_visual_children};
use nativeview_toggle::Toggle;
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

#[inline]
fn scale_alpha(c: Rgba, factor: f32) -> Rgba {
    let a = (f32::from(c.a()) * factor.clamp(0.0, 1.0)).round() as u8;
    Rgba::new(c.r(), c.g(), c.b(), a)
}

#[inline]
fn positive_points(len: Length) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        0.0
    }
}

/// [`SkiaTableSystem`] plugin painting standalone [`Toggle`] (`nv.toggle`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleSkiaSystem;

impl SkiaTableSystem for ToggleSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Toggle::slot()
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
        // Defer to visual fallback children (e.g. `nativeview-ui::Switch` track/thumb), but ignore
        // non-visual form/hidden children (`HiddenInput` or `display: none`).
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Toggle>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let bw = vis
            .as_ref()
            .map(|v| v.border_width())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(0.0);
        let (pl, pr, pt, pb) = store
            .try_row::<Layout>(node)
            .map_or((0.0, 0.0, 0.0, 0.0), |l| {
                (
                    positive_points(l.padding_left()),
                    positive_points(l.padding_right()),
                    positive_points(l.padding_top()),
                    positive_points(l.padding_bottom()),
                )
            });
        let ix = pl + bw;
        let iy = pt + bw;
        let iw = w - ix - (pr + bw);
        let ih = h - iy - (pb + bw);
        if !iw.is_finite() || !ih.is_finite() || iw <= 0.0 || ih <= 0.0 {
            return false;
        }

        let track_h = ih.min(iw / 1.5);
        let track_w = (track_h * 1.8).min(iw);
        if track_h <= 0.0 || track_w <= 0.0 {
            return false;
        }
        let ox = ix + (iw - track_w) * 0.5;
        let oy = iy + (ih - track_h) * 0.5;
        let radius = track_h * 0.5;

        let checked = row.checked();
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;

        // The compositor already applies `Visual::opacity()` on `effect_node`, so never double-dim
        // when `Visual::opacity` is explicitly < 1.0.
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let disabled_alpha = if disabled && !has_explicit_opacity {
            0.5
        } else {
            1.0
        };

        let track_base = if checked {
            row.tint().unwrap_or_else(|| Rgba::rgb(0, 122, 255))
        } else {
            Rgba::new(142, 142, 147, 96)
        };
        let track_rgba = scale_alpha(track_base, disabled_alpha);

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(PaintStyle::Fill)
            .set_color(Color::from_argb(
                track_rgba.a(),
                track_rgba.r(),
                track_rgba.g(),
                track_rgba.b(),
            ));
        let track_rrect = RRect::new_rect_xy(Rect::from_xywh(ox, oy, track_w, track_h), radius, radius);
        canvas.draw_rrect(track_rrect, &paint);

        let inset = (track_h * 0.1).clamp(1.5, 3.0).min(track_h * 0.4);
        let thumb_r = (track_h * 0.5 - inset).max(1.0);
        let thumb_cx = if checked {
            ox + track_w - inset - thumb_r
        } else {
            ox + inset + thumb_r
        };
        let thumb_cy = oy + track_h * 0.5;
        let thumb_alpha = if disabled && !has_explicit_opacity {
            180
        } else {
            255
        };
        paint.set_color(Color::from_argb(thumb_alpha, 255, 255, 255));
        canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, &paint);
        true
    }
}

/// Registers [`ToggleSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(ToggleSkiaSystem);
}

#[cfg(test)]
mod tests;
