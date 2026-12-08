//! Skia adapter for `nativeview-button` (`SkiaTableSystem`).
//!
//! Paints a native-style rounded button (policy fill/border only when `Visual` does not already
//! paint them, disabled opacity modulation only when `Visual::opacity` is unset, centered `label`
//! clipped to horizontal padding, or three loading dots) when a [`Button`] (`nv.button`) node has
//! no visual children. Defers (`return false`) when visual children exist.

#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_button::policy::{
    button_border_width, button_corner_radius, button_font_size, button_padding_x,
    button_variant_border, button_variant_fg, button_variant_fill,
};
use nativeview_button::{Button, ButtonVariant};
use nativeview_store::{Length, NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use skia_safe::{ClipOp, Color, Paint, PaintStyle, RRect, Rect};

#[inline]
fn scale_alpha(c: Rgba, factor: f32) -> Rgba {
    let a = (f32::from(c.a()) * factor.clamp(0.0, 1.0)).round() as u8;
    Rgba::new(c.r(), c.g(), c.b(), a)
}

#[inline]
fn set_paint_rgba(paint: &mut Paint, style: PaintStyle, c: Rgba) {
    paint
        .set_style(style)
        .set_color(Color::from_argb(c.a(), c.r(), c.g(), c.b()));
}

#[inline]
fn resolve_pad(len: Length, fallback: f32) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        fallback
    }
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
        // Defer to visual children, ignoring hidden/form children (`display: none`).
        if has_visual_children(store, node) {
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

        // The compositor already applies `Visual::opacity()` on `effect_node`, so never re-apply
        // explicit opacity here; only dim disabled/loading buttons when `Visual::opacity` is unset.
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);
        let disabled_alpha = if disabled && !has_explicit_opacity {
            0.5
        } else {
            1.0
        };

        // The compositor already paints explicit `Visual` backgrounds (`background` /
        // `background_fill`) and borders (`border_width > 0`) including `StateRules`; only paint
        // default policy fill/border when `Visual` leaves them unset.
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);

        let explicit_zero_radius = vis.as_ref().is_some_and(|v| {
            v.border_radius() == 0.0
                && !has_explicit_bg
                && !has_explicit_border
                && !has_explicit_opacity
                && v.z_index().is_none()
                && v.visibility() == Visibility::Inherit
                && v.box_shadows().is_none()
                && v.outline_width() <= 0.0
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
                    button_corner_radius()
                }
            })
            .min(h * 0.5)
            .min(w * 0.5);

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let is_dark = target.is_dark_color_scheme();
        if !has_explicit_bg {
            let default_fill = match (variant, tint) {
                (ButtonVariant::Primary, Some(t)) => t,
                (ButtonVariant::Secondary, _) if is_dark => Rgba::rgb(0x27, 0x31, 0x42),
                _ => button_variant_fill(variant),
            };
            let fill_eff = scale_alpha(default_fill, disabled_alpha);
            if fill_eff.a() > 0 {
                set_paint_rgba(&mut paint, PaintStyle::Fill, fill_eff);
                let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
                canvas.draw_rrect(rrect, &paint);
            }
        }

        if !has_explicit_border {
            let default_border = match (variant, tint) {
                (ButtonVariant::Outline | ButtonVariant::Secondary, Some(t)) => t,
                (ButtonVariant::Secondary, _) if is_dark => Rgba::rgb(0x3A, 0x44, 0x58),
                (ButtonVariant::Outline, _) if is_dark => Rgba::rgb(0x47, 0x55, 0x69),
                _ => button_variant_border(variant),
            };
            let border_eff = scale_alpha(default_border, disabled_alpha);
            if border_eff.a() > 0 {
                let border_w = button_border_width();
                let half = border_w * 0.5;
                let bw = (w - border_w).max(0.0);
                let bh = (h - border_w).max(0.0);
                let br = (radius - half).max(0.0);
                paint.set_stroke_width(border_w);
                set_paint_rgba(&mut paint, PaintStyle::Stroke, border_eff);
                let stroke_rrect = RRect::new_rect_xy(Rect::from_xywh(half, half, bw, bh), br, br);
                canvas.draw_rrect(stroke_rrect, &paint);
            }
        }

        let default_fg = match (variant, tint) {
            (ButtonVariant::Ghost | ButtonVariant::Outline, Some(t)) => t,
            (ButtonVariant::Secondary | ButtonVariant::Outline | ButtonVariant::Ghost, _) if is_dark => {
                Rgba::rgb(0xF1, 0xF5, 0xF9)
            }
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

        let fg_eff = scale_alpha(fg, disabled_alpha);
        if row.loading() {
            let dot_r = (h * 0.08).clamp(2.0, 4.0);
            let spacing = dot_r * 3.2;
            let cx = w * 0.5;
            let cy = h * 0.5;
            set_paint_rgba(&mut paint, PaintStyle::Fill, fg_eff);
            for offset in [-spacing, 0.0, spacing] {
                canvas.draw_circle((cx + offset, cy), dot_r, &paint);
            }
        } else {
            let label = row.label();
            if !label.is_empty() && fg_eff.a() > 0 {
                let default_pad_x = button_padding_x(size);
                let (pad_l, pad_r) = store
                    .try_row::<Layout>(node)
                    .map_or((default_pad_x, default_pad_x), |l| {
                        (
                            resolve_pad(l.padding_left(), default_pad_x),
                            resolve_pad(l.padding_right(), default_pad_x),
                        )
                    });
                let clip_left = pad_l.min(w * 0.5);
                let clip_right = (w - pad_r).max(clip_left);
                let content_w = (clip_right - clip_left).max(0.0);
                if content_w > 0.0 {
                    let text_style = PluginTextStyle {
                        font_size,
                        font_weight,
                        color: fg_eff,
                        monospace: false,
                    };
                    let (tw, th) = target.measure_text(label, text_style);
                    let tx = clip_left + ((content_w - tw) * 0.5).max(0.0);
                    let ty = ((h - th) * 0.5).max(0.0);
                    canvas.save();
                    canvas.clip_rect(
                        Rect::from_ltrb(clip_left, 0.0, clip_right, h),
                        ClipOp::Intersect,
                        false,
                    );
                    target.draw_text(label, tx, ty, text_style);
                    canvas.restore();
                }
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
