//! Closed-form spring curve sampling, SVG rendering, presets, and drag physics configuration
//! for the Motion interactive stage.

use nativeview_abi::ColorRgba;
use nativeview_motion::{
    DecaySpec, DragAxis, DragConfig, RubberBandSpec, SpringSpec, SpringState,
};
use nativeview_svg::{SvgPicture, VectorPathCmd, VectorShape};
use nativeview_ui::Theme;

use crate::bento::primitives::{alpha, circle_cmds, line_cmds};

/// Horizontal detent offsets (logical px from rail center).
pub(super) const DETENTS: [f32; 3] = [-84.0, 0.0, 84.0];
/// SVG viewBox dimensions for the live closed-form spring response curve (fits 400 px stage).
pub(crate) const CURVE_W: f32 = 350.0;
pub(crate) const CURVE_H: f32 = 44.0;
const CURVE_SAMPLES: usize = 72;
const CURVE_WINDOW_S: f32 = 1.1;

/// Built-in [`SpringSpec`] presets offered in the stage's segmented selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpringPreset {
    Snappy,
    Gentle,
    Bouncy,
    Stiff,
}

impl SpringPreset {
    pub(super) const ALL: [Self; 4] = [Self::Snappy, Self::Gentle, Self::Bouncy, Self::Stiff];

    pub(super) const fn id(self) -> &'static str {
        match self {
            Self::Snappy => "snappy",
            Self::Gentle => "gentle",
            Self::Bouncy => "bouncy",
            Self::Stiff => "stiff",
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Snappy => "Snappy",
            Self::Gentle => "Gentle",
            Self::Bouncy => "Bouncy",
            Self::Stiff => "Stiff",
        }
    }

    pub(crate) const fn spec(self) -> SpringSpec {
        match self {
            Self::Snappy => SpringSpec::snappy(),
            Self::Gentle => SpringSpec::gentle(),
            Self::Bouncy => SpringSpec::bouncy(),
            Self::Stiff => SpringSpec::stiff(),
        }
    }

    pub(super) fn from_params(stiffness: f32, damping: f32, mass: f32) -> Option<Self> {
        Self::ALL.into_iter().find(|p| {
            let s = p.spec();
            (s.stiffness - stiffness).abs() < 0.5
                && (s.damping - damping).abs() < 0.25
                && (s.mass - mass).abs() < 0.04
        })
    }
}

/// Sampled unit step response `(samples, peak_overshoot_pct)` computed with `SpringState::eval_at`.
pub(crate) fn sample_spring_curve(spec: SpringSpec) -> ([f32; CURVE_SAMPLES], f32) {
    let start = SpringState::new(0.0, 1.0);
    let mut peak = 1.0_f32;
    let samples = std::array::from_fn(|i| {
        let t = CURVE_WINDOW_S * (i as f32) / ((CURVE_SAMPLES - 1) as f32);
        let v = start.eval_at(&spec, t).0;
        if v > peak {
            peak = v;
        }
        v
    });
    let overshoot_pct = ((peak - 1.0).max(0.0) * 100.0).round();
    (samples, overshoot_pct)
}

/// Builds the live vector curve (or reduced-motion instant step) for `spec`.
pub(crate) fn build_response_curve_svg(spec: SpringSpec, reduced: bool, theme: &Theme) -> SvgPicture {
    let (x0, x1) = (6.0, CURVE_W - 6.0);
    let (y_base, y_target, y_top) = (CURVE_H - 7.0, 18.0, 4.0);
    let span = y_base - y_target;
    let accent = theme.status.accent.solid;
    let ink = theme.text.primary;
    let amber = ColorRgba::rgb(245, 158, 11);

    let (samples, overshoot_pct) = sample_spring_curve(spec);
    let max_val = samples.iter().copied().fold(1.25_f32, f32::max).max(1.25);
    let y_of = |v: f32| -> f32 {
        let scaled = if v <= 1.0 {
            y_base - span * v
        } else {
            let over = (v - 1.0) / (max_val - 1.0).max(0.25);
            (y_target - (y_target - y_top) * over).max(y_top)
        };
        scaled.clamp(y_top, CURVE_H - 2.0)
    };

    let mut shapes = Vec::with_capacity(28);
    for step_s in [0.25_f32, 0.5, 0.75, 1.0] {
        let tx = x0 + (x1 - x0) * (step_s / CURVE_WINDOW_S);
        shapes.push(VectorShape::stroked(line_cmds(tx, y_top, tx, y_base), alpha(ink, 20), 1.0));
    }
    shapes.push(VectorShape::stroked(line_cmds(x0, y_base, x1, y_base), alpha(ink, 42), 1.0));
    let mut dx = x0;
    while dx < x1 {
        shapes.push(VectorShape::stroked(
            line_cmds(dx, y_target, (dx + 4.0).min(x1), y_target),
            alpha(ink, 62),
            1.0,
        ));
        dx += 8.0;
    }

    let mut curve_cmds = Vec::with_capacity(CURVE_SAMPLES);
    let mut peak_pt = (x0, y_base);
    let mut peak_val = f32::MIN;
    for (i, &v) in samples.iter().enumerate() {
        let px = x0 + (x1 - x0) * (i as f32) / ((CURVE_SAMPLES - 1) as f32);
        let py = y_of(v);
        if v > peak_val {
            peak_val = v;
            peak_pt = (px, py);
        }
        curve_cmds.push(if i == 0 {
            VectorPathCmd::MoveTo(px, py)
        } else {
            VectorPathCmd::LineTo(px, py)
        });
    }

    if reduced {
        shapes.push(VectorShape::stroked(curve_cmds, alpha(ink, 45), 1.25));
        let step_cmds = vec![
            VectorPathCmd::MoveTo(x0, y_base),
            VectorPathCmd::LineTo(x0, y_target),
            VectorPathCmd::LineTo(x1, y_target),
        ];
        shapes.push(VectorShape::stroked(step_cmds, amber, 2.2));
        shapes.push(VectorShape::filled(circle_cmds(x0, y_target, 3.2), amber));
    } else {
        let mut area_cmds = curve_cmds.clone();
        area_cmds.extend([
            VectorPathCmd::LineTo(x1, y_base),
            VectorPathCmd::LineTo(x0, y_base),
            VectorPathCmd::Close,
        ]);
        shapes.push(VectorShape::filled(area_cmds, alpha(accent, 34)));
        shapes.push(VectorShape::stroked(curve_cmds, accent, 2.0));
        if overshoot_pct >= 2.0 {
            shapes.push(VectorShape::filled(circle_cmds(peak_pt.0, peak_pt.1, 4.5), alpha(accent, 52)));
            shapes.push(VectorShape::filled(circle_cmds(peak_pt.0, peak_pt.1, 2.3), accent));
        }
        let settle_t = spec.settle_duration_s().clamp(0.0, CURVE_WINDOW_S);
        let settle_x = x0 + (x1 - x0) * (settle_t / CURVE_WINDOW_S);
        shapes.push(VectorShape::filled(
            circle_cmds(settle_x, y_target, 3.0),
            ColorRgba::rgb(16, 185, 129),
        ));
    }

    SvgPicture::new((0.0, 0.0, CURVE_W, CURVE_H), shapes)
}

pub(super) fn drag_config_for(spec: SpringSpec) -> DragConfig {
    DragConfig::new()
        .axis(DragAxis::X)
        .bounds_x(DETENTS[0], DETENTS[2])
        .elastic(Some(RubberBandSpec::apple()))
        .momentum(Some(DecaySpec::apple()))
        .snap_points_x(DETENTS)
        .spring(spec)
        .reduced_motion_instant(true)
}

pub(super) fn quantized_spec_key(spec: SpringSpec) -> (i32, i32, i32) {
    (
        spec.stiffness.round() as i32,
        spec.damping.round() as i32,
        (spec.mass * 10.0).round() as i32,
    )
}

pub(super) fn trailing_spec(spec: SpringSpec) -> SpringSpec {
    SpringSpec::new(
        (spec.stiffness * 0.58).max(40.0),
        (spec.damping * 0.72).max(4.0),
        spec.mass,
    )
}

pub(crate) fn format_readout(preset: Option<SpringPreset>, spec: SpringSpec, reduced: bool) -> String {
    if reduced {
        return "Reduced motion · instant snap (0ms)".to_owned();
    }
    let name = preset.map_or("Custom", SpringPreset::label);
    let zeta = spec.damping_ratio();
    let settle_ms = (spec.settle_duration_s() * 1000.0).round() as u32;
    let (_, overshoot) = sample_spring_curve(spec);
    if overshoot >= 1.0 {
        format!("{name} · ζ {zeta:.2} · {settle_ms}ms · +{overshoot:.0}%")
    } else {
        format!("{name} · ζ {zeta:.2} · {settle_ms}ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_curve_reflects_preset_damping_and_overshoot() {
        let (_, bouncy_over) = sample_spring_curve(SpringPreset::Bouncy.spec());
        let (_, stiff_over) = sample_spring_curve(SpringPreset::Stiff.spec());
        assert!(bouncy_over > 15.0, "bouncy should visibly overshoot: {bouncy_over}%");
        assert!(stiff_over <= 1.0, "stiff should have near-zero overshoot: {stiff_over}%");
    }

    #[test]
    fn preset_lookup_distinguishes_presets_and_custom_params() {
        assert_eq!(SpringPreset::from_params(400.0, 30.0, 1.0), Some(SpringPreset::Snappy));
        assert_eq!(SpringPreset::from_params(320.0, 14.0, 1.0), Some(SpringPreset::Bouncy));
        assert_eq!(SpringPreset::from_params(250.0, 12.0, 1.4), None);
    }

    #[test]
    fn readout_reports_reduced_motion_and_spring_metrics() {
        assert_eq!(
            format_readout(Some(SpringPreset::Bouncy), SpringPreset::Bouncy.spec(), true),
            "Reduced motion · instant snap (0ms)"
        );
        let full = format_readout(Some(SpringPreset::Bouncy), SpringPreset::Bouncy.spec(), false);
        assert!(full.contains("Bouncy") && full.contains("ζ") && full.contains("+"), "{full}");
        let custom = format_readout(None, SpringSpec::new(280.0, 22.0, 1.2), false);
        assert!(custom.starts_with("Custom ·"), "{custom}");
    }
}
