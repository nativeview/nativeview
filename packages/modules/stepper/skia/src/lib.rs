//! Skia adapter for `nativeview-stepper` (`SkiaTableSystem`).
//!
//! Paints a rounded split pill (`− | +`) with vertical center divider, light/dark color-scheme
//! adaptation via [`PluginCanvas::is_dark_color_scheme()`], per-half disabled dimming at `min`/
//! `max` when `!wraps`, RTL ordering (`−` on leading half, `+` on trailing half), and single-pass
//! disabled dimming with zero steady-state heap allocations. Also provides zero-allocation
//! RTL-aware pointer hit-testing and keyboard/pointer dispatch helpers.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_stepper::policy::{
    stepper_border_color, stepper_border_width, stepper_corner_radius, stepper_disabled_alpha,
    stepper_divider_color, stepper_glyph_color, stepper_surface_color,
};
use nativeview_stepper::{
    Stepper, StepperEventBufExt, can_decrement, can_increment, resolve_stepper_nav_key,
    step_stepper_value,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Direction, Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use skia_safe::{Color, Paint, PaintCap, PaintStyle, RRect, Rect};

/// Which half of a standalone [`Stepper`] control was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepperPart {
    /// Leading decrement (`−`) button half.
    Decrement,
    /// Trailing increment (`+`) button half.
    Increment,
}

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
fn to_sk_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

/// Hit-tests a node-local horizontal coordinate `local_x` inside a stepper of `width` pixels,
/// returning the enabled [`StepperPart`] (`Decrement` on leading half, `Increment` on trailing
/// half, honoring `Layout::direction` and fallback `is_rtl`). Performs zero heap allocations.
#[inline]
pub fn hit_test_stepper_part(
    store: &NodeStore,
    node: NodeId,
    local_x: f32,
    width: f32,
    is_rtl: bool,
) -> Option<StepperPart> {
    if !local_x.is_finite() || !width.is_finite() || width <= 0.0 || local_x < 0.0 || local_x > width
    {
        return None;
    }
    let row = store.try_row::<Stepper>(node)?;
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    let disabled = row.disabled() || core_disabled;
    if disabled {
        return None;
    }
    let eff_rtl = is_effective_rtl(store, node).unwrap_or(is_rtl);
    let in_left_half = local_x < width * 0.5;
    let part = if in_left_half != eff_rtl {
        StepperPart::Decrement
    } else {
        StepperPart::Increment
    };
    let enabled = match part {
        StepperPart::Decrement => {
            can_decrement(row.value(), row.min(), row.max(), row.wraps(), false)
        }
        StepperPart::Increment => {
            can_increment(row.value(), row.min(), row.max(), row.wraps(), false)
        }
    };
    enabled.then_some(part)
}

/// Handles a primary pointer click at `(local_x, width)` on `node`, appending
/// `StepperEvent::Change` and `Commit` to `out` when an enabled half changes the value.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_pointer_click(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    local_x: f32,
    width: f32,
    is_rtl: bool,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(part) = hit_test_stepper_part(store, node, local_x, width, is_rtl) else {
        return false;
    };
    let Some(row) = store.try_row::<Stepper>(node) else {
        return false;
    };
    let delta = match part {
        StepperPart::Decrement => -1,
        StepperPart::Increment => 1,
    };
    let Some(next) = step_stepper_value(
        row.value(),
        row.min(),
        row.max(),
        row.step(),
        row.wraps(),
        delta,
    ) else {
        return false;
    };
    out.push_stepper_change(surface, node, timestamp, next);
    out.push_stepper_commit(surface, node, timestamp, next);
    true
}

/// Handles RTL-aware keyboard stepping (`ArrowUp`, `ArrowDown`, `ArrowLeft`, `ArrowRight`, `Home`,
/// `End`) on `node`, appending `StepperEvent::Change` and `Commit` to `out` when enabled and the
/// value changes.
#[inline]
pub fn dispatch_key_down(
    store: &NodeStore,
    node: NodeId,
    surface: SurfaceId,
    timestamp: TimestampUs,
    key: &str,
    is_rtl: bool,
    out: &mut EventBatchBuf,
) -> bool {
    let Some(row) = store.try_row::<Stepper>(node) else {
        return false;
    };
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return false;
    }
    let eff_rtl = is_effective_rtl(store, node).unwrap_or(is_rtl);
    let Some(next) = resolve_stepper_nav_key(
        key,
        row.value(),
        row.min(),
        row.max(),
        row.step(),
        row.wraps(),
        eff_rtl,
    ) else {
        return false;
    };
    out.push_stepper_change(surface, node, timestamp, next);
    out.push_stepper_commit(surface, node, timestamp, next);
    true
}

/// [`SkiaTableSystem`] plugin painting standalone [`Stepper`] (`nv.stepper`) controls via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct StepperSkiaSystem;

impl SkiaTableSystem for StepperSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Stepper::slot()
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
        let Some(row) = store.try_row::<Stepper>(node) else {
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
                    stepper_corner_radius()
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

        let surface = stepper_surface_color(is_dark);
        let border = stepper_border_color(is_dark);
        let divider = stepper_divider_color(is_dark);
        let base_glyph = row
            .tint()
            .or_else(|| typo.as_ref().filter(|t| t.is_color_explicit()).map(|t| t.color()))
            .unwrap_or_else(|| stepper_glyph_color(is_dark));

        let dec_enabled = can_decrement(row.value(), row.min(), row.max(), row.wraps(), disabled);
        let inc_enabled = can_increment(row.value(), row.min(), row.max(), row.wraps(), disabled);

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, stepper_disabled_alpha());
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        // 1. Rounded split pill surface.
        if !has_explicit_bg && surface.a() > 0 {
            paint
                .set_style(PaintStyle::Fill)
                .set_color(to_sk_color(surface));
            let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
            canvas.draw_rrect(rrect, &paint);
        }

        // 2. Outer border.
        let bw = stepper_border_width().min(w * 0.25).min(h * 0.25);
        if !has_explicit_border {
            let half = bw * 0.5;
            let inner_r = (radius - half).max(0.0);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(bw)
                .set_color(to_sk_color(border));
            let stroke_rrect = RRect::new_rect_xy(
                Rect::from_xywh(half, half, (w - bw).max(0.0), (h - bw).max(0.0)),
                inner_r,
                inner_r,
            );
            canvas.draw_rrect(stroke_rrect, &paint);
        }

        // 3. Vertical center divider.
        let mid_x = w * 0.5;
        let div_inset = (h * 0.2).max(bw + 1.0).min(h * 0.45);
        if h > div_inset * 2.0 {
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(bw)
                .set_stroke_cap(PaintCap::Butt)
                .set_color(to_sk_color(divider));
            canvas.draw_line((mid_x, div_inset), (mid_x, h - div_inset), &paint);
        }

        // 4. Minus (−) on leading half and plus (+) on trailing half.
        let half_w = w * 0.5;
        let arm = (h * 0.18).min(half_w * 0.22).clamp(3.0, 7.0);
        let stroke_w = (h * 0.055).clamp(1.5, 2.25);
        let cy = h * 0.5;
        let (dec_cx, inc_cx) = if is_rtl {
            (w * 0.75, w * 0.25)
        } else {
            (w * 0.25, w * 0.75)
        };

        let dim_for_half = |c: Rgba, half_enabled: bool| -> Rgba {
            if !half_enabled && !disabled {
                let a = ((u16::from(c.a()) * 38) / 100) as u8;
                c.with_alpha(a)
            } else {
                c
            }
        };

        paint
            .set_style(PaintStyle::Stroke)
            .set_stroke_width(stroke_w)
            .set_stroke_cap(PaintCap::Round);

        // Decrement (−) glyph.
        let dec_color = dim_for_half(base_glyph, dec_enabled);
        if dec_color.a() > 0 {
            paint.set_color(to_sk_color(dec_color));
            canvas.draw_line((dec_cx - arm, cy), (dec_cx + arm, cy), &paint);
        }

        // Increment (+) glyph.
        let inc_color = dim_for_half(base_glyph, inc_enabled);
        if inc_color.a() > 0 {
            paint.set_color(to_sk_color(inc_color));
            canvas.draw_line((inc_cx - arm, cy), (inc_cx + arm, cy), &paint);
            canvas.draw_line((inc_cx, cy - arm), (inc_cx, cy + arm), &paint);
        }

        if use_disabled_layer {
            canvas.restore();
        }
        true
    }
}

/// Registers [`StepperSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(StepperSkiaSystem);
}

#[cfg(test)]
mod tests;
