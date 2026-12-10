//! Vector artwork of the overview tiles, drawn in docs-size view boxes and scaled by the
//! renderer.

use nativeview_abi::ColorRgba;
use nativeview_motion::{SpringSpec, SpringState};
use nativeview_svg::{SvgPicture, VectorPathCmd, VectorShape};

use crate::bento::BentoPalette;
use crate::bento::primitives::{alpha, circle_cmds, line_cmds, rounded_rect_cmds};

/// Spring curve view box.
pub(super) const SPRING_W: f32 = 150.0;
pub(super) const SPRING_H: f32 = 64.0;
/// FLIP twin-card view box.
pub(super) const FLIP_W: f32 = 80.0;
pub(super) const FLIP_H: f32 = 64.0;
/// Chart view box.
pub(super) const CHART_W: f32 = 250.0;
pub(super) const CHART_H: f32 = 70.0;

const SPRING_SAMPLES: usize = 72;
/// Plotted time window; the oscillation is below 1% of the travel by its end.
const SPRING_WINDOW_S: f32 = 0.9;

/// Displacement of an underdamped (`ζ = 0.4`, `0.45 s` response) `0 → 1` spring over
/// [`SPRING_WINDOW_S`], sampled with the closed-form solver `nativeview-motion` animates with
/// (`SpringState::eval_at`).
pub(super) fn spring_samples() -> [f32; SPRING_SAMPLES] {
    let spec = SpringSpec::from_damping_ratio(0.4, 0.45);
    let start = SpringState::new(0.0, 1.0);
    std::array::from_fn(|i| {
        let t = SPRING_WINDOW_S * i as f32 / (SPRING_SAMPLES - 1) as f32;
        start.eval_at(&spec, t).0
    })
}

/// Bouncy spring response: dashed rest line, soft area, curve, and release/rest dots.
pub(super) fn spring_curve(p: &BentoPalette) -> SvgPicture {
    let (x0, x1) = (5.0, SPRING_W - 6.0);
    let (y_rest, y_target) = (SPRING_H - 8.0, 16.0);
    let points: Vec<(f32, f32)> = spring_samples()
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = x0 + (x1 - x0) * i as f32 / (SPRING_SAMPLES - 1) as f32;
            (x, y_rest - (y_rest - y_target) * v)
        })
        .collect();

    let mut curve = Vec::with_capacity(points.len());
    for (i, &(x, y)) in points.iter().enumerate() {
        curve.push(if i == 0 {
            VectorPathCmd::MoveTo(x, y)
        } else {
            VectorPathCmd::LineTo(x, y)
        });
    }
    let mut area = curve.clone();
    area.extend([
        VectorPathCmd::LineTo(x1, y_rest),
        VectorPathCmd::LineTo(x0, y_rest),
        VectorPathCmd::Close,
    ]);

    let mut s = Vec::with_capacity(24);
    // Dashed target line.
    let mut x = x0;
    while x < x1 {
        s.push(VectorShape::stroked(
            line_cmds(x, y_target, (x + 4.0).min(x1), y_target),
            alpha(p.ink, 70),
            1.0,
        ));
        x += 8.0;
    }
    s.push(VectorShape::stroked(
        line_cmds(x0, y_rest, x1, y_rest),
        alpha(p.ink, 40),
        1.0,
    ));
    s.push(VectorShape::filled(area, alpha(p.accent_solid, 38)));
    s.push(VectorShape::stroked(curve, p.accent, 2.2));
    let (sx, sy) = points[0];
    let (ex, ey) = points[points.len() - 1];
    s.push(VectorShape::filled(circle_cmds(sx, sy, 2.6), p.ink_muted));
    s.push(VectorShape::filled(
        circle_cmds(ex, ey, 5.5),
        alpha(p.accent_solid, 60),
    ));
    s.push(VectorShape::filled(circle_cmds(ex, ey, 3.0), p.accent));
    SvgPicture::new((0.0, 0.0, SPRING_W, SPRING_H), s)
}

/// FLIP shared-element pair: dashed "first" card flying along an arc into the solid "last" card.
pub(super) fn flip_cards(p: &BentoPalette) -> SvgPicture {
    let mut s = Vec::with_capacity(16);
    let (fx, fy, fw, fh) = (4.0, 32.0, 28.0, 26.0);
    // Dashed outline of the departed card.
    let dash_rect = rounded_rect_cmds(fx, fy, fw, fh, 6.0);
    s.push(VectorShape::filled(dash_rect.clone(), alpha(p.ink, 10)));
    s.push(
        VectorShape::stroked(dash_rect, alpha(p.ink, 90), 1.1)
            .with_stroke_dash(nativeview_svg::StrokeDash::new([(3.0, 2.5)], 0.0)),
    );
    // Arrival card with a media block and two text lines.
    let (tx, ty, tw, th) = (40.0, 4.0, 36.0, 54.0);
    s.push(VectorShape::filled(
        rounded_rect_cmds(tx, ty, tw, th, 8.0),
        p.accent_soft,
    ));
    s.push(VectorShape::stroked(
        rounded_rect_cmds(tx, ty, tw, th, 8.0),
        p.accent_border,
        1.1,
    ));
    s.push(VectorShape::filled(
        rounded_rect_cmds(tx + 5.0, ty + 5.0, tw - 10.0, 22.0, 5.0),
        alpha(p.accent_solid, 150),
    ));
    for (dy, w) in [(32.0, 22.0), (39.0, 15.0)] {
        s.push(VectorShape::filled(
            rounded_rect_cmds(tx + 5.0, ty + dy, w, 3.0, 1.5),
            alpha(p.ink, 90),
        ));
    }
    // Flight arc with arrow head.
    s.push(VectorShape::stroked(
        vec![
            VectorPathCmd::MoveTo(fx + fw * 0.5, fy - 3.0),
            VectorPathCmd::CubicTo(fx + 12.0, 8.0, 26.0, 6.0, tx - 4.0, 16.0),
        ],
        p.accent,
        1.5,
    ));
    s.push(VectorShape::filled(
        vec![
            VectorPathCmd::MoveTo(tx - 1.5, 17.0),
            VectorPathCmd::LineTo(tx - 8.0, 13.5),
            VectorPathCmd::LineTo(tx - 6.0, 20.0),
            VectorPathCmd::Close,
        ],
        p.accent,
    ));
    SvgPicture::new((0.0, 0.0, FLIP_W, FLIP_H), s)
}

/// Grouped bars (two series) with a smoothed trend sparkline and its end marker.
pub(super) fn chart_bars(p: &BentoPalette) -> SvgPicture {
    const SERIES_A: [f32; 9] = [0.42, 0.55, 0.48, 0.66, 0.6, 0.74, 0.7, 0.86, 0.94];
    const SERIES_B: [f32; 9] = [0.3, 0.36, 0.41, 0.38, 0.5, 0.47, 0.58, 0.62, 0.7];
    let base = CHART_H - 4.0;
    let top = 6.0;
    let span = base - top;
    let group_w = CHART_W / SERIES_A.len() as f32;
    let bar_w = 9.0;

    let mut s = Vec::with_capacity(40);
    for frac in [0.0, 0.5, 1.0] {
        let y = base - span * frac;
        s.push(VectorShape::stroked(
            line_cmds(0.0, y, CHART_W, y),
            alpha(p.ink, if frac == 0.0 { 46 } else { 20 }),
            1.0,
        ));
    }
    let secondary = alpha(p.secondary, 170);
    let mut trend = Vec::with_capacity(SERIES_A.len());
    for (i, (&a, &b)) in SERIES_A.iter().zip(SERIES_B.iter()).enumerate() {
        let gx = group_w * i as f32 + (group_w - bar_w * 2.0 - 2.0) * 0.5;
        let ha = span * a;
        let hb = span * b;
        s.push(VectorShape::filled(
            rounded_rect_cmds(gx, base - ha, bar_w, ha, 2.5),
            p.accent_solid,
        ));
        s.push(VectorShape::filled(
            rounded_rect_cmds(gx + bar_w + 2.0, base - hb, bar_w, hb, 2.5),
            secondary,
        ));
        trend.push((gx + bar_w + 1.0, base - span * ((a + b) * 0.5 + 0.12)));
    }
    let mut line = Vec::with_capacity(trend.len());
    for (i, &(x, y)) in trend.iter().enumerate() {
        line.push(if i == 0 {
            VectorPathCmd::MoveTo(x, y)
        } else {
            let (px, py) = trend[i - 1];
            let mx = (px + x) * 0.5;
            VectorPathCmd::CubicTo(mx, py, mx, y, x, y)
        });
    }
    s.push(VectorShape::stroked(line, p.ink, 1.6));
    let (lx, ly) = trend[trend.len() - 1];
    s.push(VectorShape::filled(
        circle_cmds(lx, ly, 4.5),
        alpha(p.ink, 50),
    ));
    s.push(VectorShape::filled(circle_cmds(lx, ly, 2.4), p.ink));
    SvgPicture::new((0.0, 0.0, CHART_W, CHART_H), s)
}

/// Deterministic photo swatch colors of the media picker sheet.
pub(super) const PHOTO_SWATCHES: [(ColorRgba, ColorRgba); 8] = [
    (ColorRgba::rgb(251, 191, 36), ColorRgba::rgb(234, 88, 12)),
    (ColorRgba::rgb(56, 189, 248), ColorRgba::rgb(37, 99, 235)),
    (ColorRgba::rgb(52, 211, 153), ColorRgba::rgb(13, 148, 136)),
    (ColorRgba::rgb(244, 114, 182), ColorRgba::rgb(190, 24, 93)),
    (ColorRgba::rgb(167, 139, 250), ColorRgba::rgb(91, 33, 182)),
    (ColorRgba::rgb(253, 224, 71), ColorRgba::rgb(101, 163, 13)),
    (ColorRgba::rgb(148, 163, 184), ColorRgba::rgb(51, 65, 85)),
    (ColorRgba::rgb(251, 146, 60), ColorRgba::rgb(185, 28, 28)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_samples_overshoot_and_settle_on_target() {
        let s = spring_samples();
        assert!(s[0].abs() < 1e-4, "starts at rest");
        let peak = s.iter().copied().fold(f32::MIN, f32::max);
        assert!(
            peak > 1.1,
            "underdamped spring overshoots its target (peak {peak})"
        );
        assert!(
            (s[SPRING_SAMPLES - 1] - 1.0).abs() < 0.02,
            "settles on target"
        );
    }
}
