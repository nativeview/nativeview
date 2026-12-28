//! Deterministic polar Pie and Donut geometry shared across SVG, Skia, TUI, and native renderers.

use core::f32::consts::{FRAC_PI_2, TAU};

use crate::axes::PlotRect;
use crate::desc::{ChartKind, MAX_PIE_INNER_RADIUS, MAX_PIE_PADDING_ANGLE};
use crate::model::ChartSpec;
use crate::palette::ChartColorSlot;

/// One positioned angular slice inside a Pie or Donut chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieSliceArc {
    /// Original point index in `spec.series[0].points`.
    pub slice_idx: usize,
    /// Raw positive slice value.
    pub value: f32,
    /// Fraction of the total sum in `(0.0, 1.0]`.
    pub fraction: f32,
    /// Start angle in radians (clockwise from `-PI/2`, 12 o'clock).
    pub start_angle: f32,
    /// End angle in radians (clockwise from `-PI/2`).
    pub end_angle: f32,
    /// Angular midpoint in radians.
    pub mid_angle: f32,
    /// Semantic fill color slot.
    pub color_slot: ChartColorSlot,
    /// `true` when this slice is the only positive slice (full 360° circle/annulus).
    pub is_full_circle: bool,
}

impl PieSliceArc {
    /// Returns the point at `radius` and `angle` relative to `(cx, cy)`.
    #[inline]
    pub fn polar_point(cx: f32, cy: f32, radius: f32, angle: f32) -> (f32, f32) {
        (cx + radius * angle.cos(), cy + radius * angle.sin())
    }

    /// Returns the midpoint anchor `(x, y)` on the ring midpoint between `inner_radius` and `outer_radius`.
    #[inline]
    pub fn mid_anchor(&self, cx: f32, cy: f32, inner_radius: f32, outer_radius: f32) -> (f32, f32) {
        let r = if inner_radius > 0.0 {
            0.5 * (inner_radius + outer_radius)
        } else {
            outer_radius * 0.62
        };
        Self::polar_point(cx, cy, r, self.mid_angle)
    }
}

/// Complete polar layout for a `Pie` or `Donut` chart inside a [`PlotRect`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieLayout {
    /// Center X coordinate in logical pixels.
    pub cx: f32,
    /// Center Y coordinate in logical pixels.
    pub cy: f32,
    /// Inner cutout radius (`0.0` for solid Pie charts).
    pub inner_radius: f32,
    /// Outer radius in logical pixels.
    pub outer_radius: f32,
    /// Sum of all positive finite slice values.
    pub total: f32,
    /// Positioned slices in input order.
    pub slices: Vec<PieSliceArc>,
}

/// Computes deterministic Pie/Donut slice arcs for `spec` inside `plot`.
pub fn compute_pie_layout(spec: &ChartSpec, plot: PlotRect) -> PieLayout {
    let cx = plot.x + plot.w * 0.5;
    let cy = plot.y + plot.h * 0.5;
    let outer_radius = (plot.w.min(plot.h) * 0.5 - 4.0).max(1.0);
    let ratio = if spec.inner_radius_ratio.is_finite() && spec.inner_radius_ratio >= 0.0 {
        spec.inner_radius_ratio.clamp(0.0, MAX_PIE_INNER_RADIUS)
    } else if spec.kind == ChartKind::Donut {
        0.58
    } else {
        0.0
    };
    let inner_radius = outer_radius * ratio;

    let Some(series) = spec.series.first() else {
        return PieLayout { cx, cy, inner_radius, outer_radius, total: 0.0, slices: Vec::new() };
    };

    let mut positive: Vec<(usize, f32, ChartColorSlot)> = Vec::new();
    let mut total = 0.0f64;
    for (i, pt) in series.points.iter().enumerate() {
        if pt.y.is_finite() && pt.y > 0.0 {
            let slot = pt.color_slot.unwrap_or_else(|| ChartColorSlot::series(i));
            positive.push((i, pt.y, slot));
            total += f64::from(pt.y);
        }
    }
    if positive.is_empty() || !total.is_finite() || total <= 0.0 {
        return PieLayout { cx, cy, inner_radius, outer_radius, total: 0.0, slices: Vec::new() };
    }

    if positive.len() == 1 {
        let (slice_idx, value, color_slot) = positive[0];
        let start = -FRAC_PI_2;
        return PieLayout {
            cx,
            cy,
            inner_radius,
            outer_radius,
            total: total as f32,
            slices: vec![PieSliceArc {
                slice_idx,
                value,
                fraction: 1.0,
                start_angle: start,
                end_angle: start + TAU,
                mid_angle: start + core::f32::consts::PI,
                color_slot,
                is_full_circle: true,
            }],
        };
    }

    let raw_pad_deg = if spec.padding_angle.is_finite() {
        spec.padding_angle.clamp(0.0, MAX_PIE_PADDING_ANGLE)
    } else {
        0.0
    };
    let max_pad_rad = (TAU / positive.len() as f32) * 0.45;
    let pad_rad = raw_pad_deg.to_radians().min(max_pad_rad);
    let half_pad = pad_rad * 0.5;

    let mut slices = Vec::with_capacity(positive.len());
    let mut cursor = -FRAC_PI_2;
    for (slice_idx, value, color_slot) in positive {
        let fraction = (f64::from(value) / total) as f32;
        let sweep = fraction * TAU;
        let raw_end = cursor + sweep;
        let eff_pad = half_pad.min(sweep * 0.35);
        let start_angle = cursor + eff_pad;
        let end_angle = (raw_end - eff_pad).max(start_angle);
        let mid_angle = 0.5 * (start_angle + end_angle);
        slices.push(PieSliceArc {
            slice_idx,
            value,
            fraction,
            start_angle,
            end_angle,
            mid_angle,
            color_slot,
            is_full_circle: false,
        });
        cursor = raw_end;
    }

    PieLayout { cx, cy, inner_radius, outer_radius, total: total as f32, slices }
}
