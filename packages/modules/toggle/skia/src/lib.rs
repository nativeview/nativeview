//! Skia adapter for `nve-toggle` (`SkiaTableSystem`).
//!
//! Paints a clean rounded capsule track + circular thumb when a [`Toggle`] node has no fallback
//! visual children, and defers immediately (`return false`) when children exist so `nve-ui::Switch`
//! renders its own track/thumb children seamlessly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_backend_skia::{PluginCanvas, SkiaTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_tables::tables::{Display, InputKind, Layout, TextInput};
use nve_toggle::Toggle;
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

#[inline]
fn is_non_visual_child(store: &NodeStore, child: NodeId) -> bool {
    store
        .try_row::<TextInput>(child)
        .is_some_and(|ti| ti.input_kind() == InputKind::Hidden)
        || store
            .try_row::<Layout>(child)
            .is_some_and(|l| l.display() == Display::None)
}

/// `SkiaTableSystem` plugin painting standalone [`Toggle`] (`nve.toggle`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ToggleSkiaSystem;

impl SkiaTableSystem for ToggleSkiaSystem {
    fn slot(&self) -> TableSlot {
        Toggle::slot()
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn invalidates_on_children(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        // Defer to visual fallback children (e.g. `nve-ui::Switch` track/thumb), but ignore
        // non-visual form/hidden children (`HiddenInput` or `display: none`).
        if store
            .children(node)
            .iter()
            .any(|&child| !is_non_visual_child(store, child))
        {
            return false;
        }
        let Some(row) = store.try_row::<Toggle>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let track_h = h.min(w / 1.5);
        let track_w = (track_h * 1.8).min(w);
        if track_h <= 0.0 || track_w <= 0.0 {
            return false;
        }
        let ox = (w - track_w) * 0.5;
        let oy = (h - track_h) * 0.5;
        let radius = track_h * 0.5;

        let checked = row.checked();
        let disabled = row.disabled();
        let track_rgba = if checked {
            let base = row.tint().unwrap_or_else(|| Rgba::rgb(0, 122, 255));
            let alpha = if disabled { base.a() / 2 } else { base.a() };
            Rgba::new(base.r(), base.g(), base.b(), alpha)
        } else {
            Rgba::new(142, 142, 147, if disabled { 48 } else { 96 })
        };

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
        let thumb_alpha = if disabled { 180 } else { 255 };
        paint.set_color(Color::from_argb(thumb_alpha, 255, 255, 255));
        canvas.draw_circle((thumb_cx, thumb_cy), thumb_r, &paint);
        true
    }
}

#[cfg(test)]
mod tests;
