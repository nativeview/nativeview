//! Stack-only zero-allocation `mix-blend-mode` + `mask-image` state and cell filler for TUI.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{sample_normalized_stops, GradientStop, LinearGradient};
use nativeview_tables::tables::{BlendMode, MaskImage, MaskImageKind, MaskMode};

use crate::cell::CellGrid;
use crate::color::{apply_opacity, blend_mode_rgba, TermColor};
use crate::units::CellMetrics;

use super::helpers::{clamp_rounded_clip, is_cell_clipped_by_rounded};

const STACK_CAP: usize = 64;
const MAX_TUI_MASK_STOPS: usize = 8;

#[derive(Clone, Copy)]
enum TuiMaskKind {
    None,
    Linear { angle_deg: f32 },
    Radial { cx: f32, cy: f32, rx: f32, ry: f32 },
    Conic { cx: f32, cy: f32, start_angle_rad: f32 },
}

#[derive(Clone, Copy)]
struct TuiMaskEntry {
    rect: LayoutRect,
    mode: MaskMode,
    kind: TuiMaskKind,
    stops: [GradientStop; MAX_TUI_MASK_STOPS],
    stop_len: u8,
}

impl TuiMaskEntry {
    const EMPTY: Self = Self {
        rect: LayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 },
        mode: MaskMode::Alpha,
        kind: TuiMaskKind::None,
        stops: [GradientStop { offset: 0.0, color: ColorRgba::TRANSPARENT }; MAX_TUI_MASK_STOPS],
        stop_len: 0,
    };

    fn from_mask(rect: LayoutRect, mask: &MaskImage) -> Self {
        let mut entry = Self { rect, mode: mask.mode, ..Self::EMPTY };
        let src_stops: &[GradientStop] = match &mask.kind {
            MaskImageKind::Linear { angle_deg, stops } => {
                entry.kind = TuiMaskKind::Linear { angle_deg: *angle_deg };
                stops
            }
            MaskImageKind::Radial { cx, cy, rx, ry, stops } => {
                entry.kind = TuiMaskKind::Radial { cx: *cx, cy: *cy, rx: *rx, ry: *ry };
                stops
            }
            MaskImageKind::Conic { cx, cy, start_angle_rad, stops } => {
                entry.kind = TuiMaskKind::Conic { cx: *cx, cy: *cy, start_angle_rad: *start_angle_rad };
                stops
            }
            MaskImageKind::Image { .. } | MaskImageKind::Cutout { .. } => return entry,
        };
        if src_stops.len() <= MAX_TUI_MASK_STOPS {
            let n = src_stops.len();
            entry.stops[..n].copy_from_slice(src_stops);
            entry.stop_len = n as u8;
        } else {
            let last = src_stops.len() - 1;
            for (i, dst) in entry.stops.iter_mut().enumerate().take(MAX_TUI_MASK_STOPS) {
                let idx = (i * last) / (MAX_TUI_MASK_STOPS - 1);
                *dst = src_stops[idx];
            }
            entry.stop_len = MAX_TUI_MASK_STOPS as u8;
        }
        entry
    }
}

/// Zero-allocation stack tracking active CSS `mix-blend-mode` and `mask-image` scopes.
pub(super) struct TuiEffectStack {
    blend_stack: [BlendMode; STACK_CAP],
    blend_len: usize,
    blend_overflow: usize,
    cur_blend: BlendMode,
    mask_stack: [TuiMaskEntry; STACK_CAP],
    mask_len: usize,
    mask_overflow: usize,
}

impl TuiEffectStack {
    pub(super) const fn new() -> Self {
        Self {
            blend_stack: [BlendMode::Normal; STACK_CAP],
            blend_len: 0,
            blend_overflow: 0,
            cur_blend: BlendMode::Normal,
            mask_stack: [TuiMaskEntry::EMPTY; STACK_CAP],
            mask_len: 0,
            mask_overflow: 0,
        }
    }

    #[inline]
    pub(super) fn is_active(&self) -> bool {
        !self.cur_blend.is_normal() || self.mask_len > 0
    }

    #[inline]
    pub(super) fn push_blend_mode(&mut self, mode: BlendMode) {
        if self.blend_len < STACK_CAP {
            self.blend_stack[self.blend_len] = self.cur_blend;
            self.blend_len += 1;
            self.cur_blend = mode;
        } else {
            self.blend_overflow += 1;
        }
    }

    #[inline]
    pub(super) fn pop_blend_mode(&mut self) {
        if self.blend_overflow > 0 {
            self.blend_overflow -= 1;
        } else if self.blend_len > 0 {
            self.blend_len -= 1;
            self.cur_blend = self.blend_stack[self.blend_len];
        }
    }

    #[inline]
    pub(super) fn push_mask_layer(&mut self, world_rect: LayoutRect, mask: &MaskImage) {
        if self.mask_len < STACK_CAP {
            self.mask_stack[self.mask_len] = TuiMaskEntry::from_mask(world_rect, mask);
            self.mask_len += 1;
        } else {
            self.mask_overflow += 1;
        }
    }

    #[inline]
    pub(super) fn pop_mask_layer(&mut self) {
        if self.mask_overflow > 0 {
            self.mask_overflow -= 1;
        } else if self.mask_len > 0 {
            self.mask_len -= 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn fill_cell_rect(
        &self,
        grid: &mut CellGrid,
        metrics: CellMetrics,
        rounded: &[Option<(LayoutRect, f32)>],
        rect: LayoutRect,
        radius: f32,
        effective: ColorRgba,
        sx: i32,
        sy: i32,
        ex: i32,
        ey: i32,
    ) {
        let self_rounded = clamp_rounded_clip(rect, radius, metrics);
        let has_rounded = !rounded.is_empty() || self_rounded.is_some();
        let has_blend = !self.cur_blend.is_normal();
        let masks = &self.mask_stack[..self.mask_len];
        for cy in sy..ey {
            let uy = cy as u16;
            let wy = (f32::from(uy) + 0.5) * metrics.cell_height;
            for cx in sx..ex {
                let ux = cx as u16;
                if has_rounded
                    && ((!rounded.is_empty() && is_cell_clipped_by_rounded(ux, uy, metrics, rounded))
                        || (self_rounded.is_some()
                            && is_cell_clipped_by_rounded(ux, uy, metrics, &[self_rounded])))
                {
                    continue;
                }
                let src = if !masks.is_empty() {
                    let wx = (f32::from(ux) + 0.5) * metrics.cell_width;
                    apply_opacity(effective, sample_mask_stack_alpha(masks, wx, wy))
                } else {
                    effective
                };
                if src.a == 0 {
                    continue;
                }
                let term = if !has_blend && src.a == 255 {
                    TermColor::from_rgba(src)
                } else {
                    TermColor::from_rgba(blend_mode_rgba(src, grid.cell_bg_rgba(ux, uy), self.cur_blend))
                };
                grid.fill_cell_bg(ux, uy, term);
            }
        }
    }
}

#[inline]
fn sample_mask_stack_alpha(stack: &[TuiMaskEntry], wx: f32, wy: f32) -> f32 {
    let mut alpha = 1.0f32;
    for entry in stack {
        let n = entry.stop_len as usize;
        if n == 0 || !entry.rect.is_finite_non_empty() {
            continue;
        }
        let r = entry.rect;
        let t = match entry.kind {
            TuiMaskKind::None => continue,
            TuiMaskKind::Linear { angle_deg } => {
                let (p0, p1) = LinearGradient::endpoints_for(angle_deg, r.x, r.y, r.width, r.height);
                let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
                let len2 = dx * dx + dy * dy;
                if len2 <= 1e-6 { 0.0 } else { (((wx - p0.0) * dx + (wy - p0.1) * dy) / len2).clamp(0.0, 1.0) }
            }
            TuiMaskKind::Radial { cx, cy, rx, ry } => {
                let ox = r.x + r.width * if cx.is_finite() { cx } else { 0.5 };
                let oy = r.y + r.height * if cy.is_finite() { cy } else { 0.5 };
                let erx = (if rx.is_finite() { rx.max(1e-4) } else { 1.0 }) * r.width * 0.5;
                let ery = (if ry.is_finite() { ry.max(1e-4) } else { 1.0 }) * r.height * 0.5;
                (((wx - ox) / erx).hypot((wy - oy) / ery)).clamp(0.0, 1.0)
            }
            TuiMaskKind::Conic { cx, cy, start_angle_rad } => {
                let ox = r.x + r.width * if cx.is_finite() { cx } else { 0.5 };
                let oy = r.y + r.height * if cy.is_finite() { cy } else { 0.5 };
                let angle = (wx - ox).atan2(-(wy - oy)) - if start_angle_rad.is_finite() { start_angle_rad } else { 0.0 };
                angle.rem_euclid(core::f32::consts::TAU) / core::f32::consts::TAU
            }
        };
        let c = sample_normalized_stops(&entry.stops[..n], t);
        let a = f32::from(c.a) / 255.0;
        let factor = match entry.mode {
            MaskMode::Alpha => a,
            MaskMode::Luminance => {
                let lum = (0.2126 * f32::from(c.r) + 0.7152 * f32::from(c.g) + 0.0722 * f32::from(c.b)) / 255.0;
                (lum * a).clamp(0.0, 1.0)
            }
        };
        alpha *= factor;
    }
    alpha.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_mask_entry_preserves_final_stop_above_cap() {
        let stops: Vec<GradientStop> = (0..12)
            .map(|i| {
                let t = i as f32 / 11.0;
                let a = if i == 11 { 0 } else { 255 };
                GradientStop::new(t, ColorRgba::rgba(255, 255, 255, a))
            })
            .collect();
        let mask = MaskImage::linear(180.0, stops);
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let entry = TuiMaskEntry::from_mask(rect, &mask);
        assert_eq!(entry.stop_len as usize, MAX_TUI_MASK_STOPS);
        assert_eq!(entry.stops[0].offset, 0.0);
        assert_eq!(entry.stops[0].color.a, 255);
        assert_eq!(entry.stops[MAX_TUI_MASK_STOPS - 1].offset, 1.0);
        assert_eq!(entry.stops[MAX_TUI_MASK_STOPS - 1].color.a, 0);
        assert!(sample_mask_stack_alpha(&[entry], 50.0, 99.9) < 0.05);
        assert!(sample_mask_stack_alpha(&[entry], 50.0, 0.1) > 0.95);
    }
}
