//! Skia adapter for `nativeview-button` (`SkiaTableSystem`).
//!
//! Paints a native-style rounded button (fill, border for `Outline`/`Secondary`, disabled/loading
//! opacity modulation, centered `label` or three loading dots) when an [`Button`] (`nv.button`)
//! node has no visual children, respecting explicit `Visual` and `Typography` overrides and
//! falling back to [`nativeview_button::policy::BUTTON_POLICY`]. Defers (`return false`) when
//! visual children exist.

#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_button::policy::{
    button_border_width, button_corner_radius, button_font_size, button_variant_border,
    button_variant_fg, button_variant_fill,
};
use nativeview_button::{Button, ButtonVariant};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Display, Interaction, Layout, Typography, Visual};
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

#[inline]
fn is_non_visual_child(store: &NodeStore, child: NodeId) -> bool {
    store
        .try_row::<Layout>(child)
        .is_some_and(|l| l.display() == Display::None)
}

#[inline]
fn scale_alpha(c: Rgba, factor: f32) -> Rgba {
    let a = (f32::from(c.a()) * factor.clamp(0.0, 1.0)).round() as u8;
    Rgba::new(c.r(), c.g(), c.b(), a)
}

#[inline]
fn to_skia_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

/// [`SkiaTableSystem`] plugin painting standalone [`Button`] (`nv.button`) nodes via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonSkiaSystem;

impl SkiaTableSystem for ButtonSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Button::slot()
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
        TableSet(Visual::slot().bit() | Typography::slot().bit() | Interaction::slot().bit())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        // Defer to visual children, ignoring hidden/form children (`display: none`).
        if store
            .children(node)
            .iter()
            .any(|&child| !is_non_visual_child(store, child))
        {
            return false;
        }
        let Some(row) = store.try_row::<Button>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let variant = row.variant();
        let size = row.size();
        let tint = row.tint();
        let vis = store.try_row::<Visual>(node);
        let typo = store.try_row::<Typography>(node);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || row.loading() || core_disabled;

        let explicit_opacity = vis
            .as_ref()
            .map(|v| v.opacity())
            .filter(|o| o.is_finite() && *o >= 0.0 && *o < 1.0);
        let opacity = explicit_opacity.unwrap_or(if disabled { 0.5 } else { 1.0 });

        let default_fill = match (variant, tint) {
            (ButtonVariant::Primary, Some(t)) => t,
            _ => button_variant_fill(variant),
        };
        let fill = vis
            .as_ref()
            .map(|v| v.background())
            .filter(|bg| bg.a() > 0)
            .unwrap_or(default_fill);

        let default_border = match (variant, tint) {
            (ButtonVariant::Outline | ButtonVariant::Secondary, Some(t)) => t,
            _ => button_variant_border(variant),
        };
        let border_w = vis
            .as_ref()
            .map(|v| v.border_width())
            .filter(|bw| bw.is_finite() && *bw > 0.0)
            .unwrap_or(if default_border.a() > 0 {
                button_border_width()
            } else {
                0.0
            });
        let border_color = vis
            .as_ref()
            .map(|v| v.border_color())
            .filter(|bc| bc.a() > 0)
            .unwrap_or(default_border);

        let radius = vis
            .as_ref()
            .map(|v| v.border_radius())
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or_else(button_corner_radius)
            .min(h * 0.5)
            .min(w * 0.5);

        let default_fg = match (variant, tint) {
            (ButtonVariant::Ghost | ButtonVariant::Outline, Some(t)) => t,
            _ => button_variant_fg(variant),
        };
        let fg = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| t.color())
            .unwrap_or(default_fg);
        let font_size = typo
            .as_ref()
            .filter(|t| t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0)
            .map(|t| t.font_size())
            .unwrap_or_else(|| button_font_size(size));
        let font_weight = typo
            .as_ref()
            .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
            .map(|t| t.font_weight())
            .unwrap_or(600);

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let fill_eff = scale_alpha(fill, opacity);
        if fill_eff.a() > 0 {
            paint
                .set_style(PaintStyle::Fill)
                .set_color(to_skia_color(fill_eff));
            let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
            canvas.draw_rrect(rrect, &paint);
        }

        let border_eff = scale_alpha(border_color, opacity);
        if border_w > 0.0 && border_eff.a() > 0 {
            let half = border_w * 0.5;
            let bw = (w - border_w).max(0.0);
            let bh = (h - border_w).max(0.0);
            let br = (radius - half).max(0.0);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(border_w)
                .set_color(to_skia_color(border_eff));
            let stroke_rrect = RRect::new_rect_xy(Rect::from_xywh(half, half, bw, bh), br, br);
            canvas.draw_rrect(stroke_rrect, &paint);
        }

        let fg_eff = scale_alpha(fg, opacity);
        if row.loading() {
            let dot_r = (h * 0.08).clamp(2.0, 4.0);
            let spacing = dot_r * 3.2;
            let cx = w * 0.5;
            let cy = h * 0.5;
            paint
                .set_style(PaintStyle::Fill)
                .set_color(to_skia_color(fg_eff));
            for offset in [-spacing, 0.0, spacing] {
                canvas.draw_circle((cx + offset, cy), dot_r, &paint);
            }
        } else {
            let label = row.label();
            if !label.is_empty() && fg_eff.a() > 0 {
                let text_style = PluginTextStyle {
                    font_size,
                    font_weight,
                    color: fg_eff,
                    monospace: false,
                };
                let (tw, th) = target.measure_text(label, text_style);
                let tx = ((w - tw) * 0.5).max(0.0);
                let ty = ((h - th) * 0.5).max(0.0);
                target.draw_text(label, tx, ty, text_style);
            }
        }

        true
    }
}

/// Registers [`ButtonSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(ButtonSkiaSystem);
}

#[cfg(test)]
mod tests;
