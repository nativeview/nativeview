//! Custom vector artwork helpers for the 3×3 complications gallery:
//! hexagonal AQI particle cluster, timer inner bezel, sweeping satellite radar beam,
//! analog clock hands, and slanted falling raindrops.

use core::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_svg::{
    Affine2D, CircularArc, FillRule, GradientStop, LinearGradient, Paint, RadialGradient,
    SpreadMethod, StrokeCap, SvgItem, SvgPicture, SvgValue, VectorPathCmd, VectorShape,
};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{table_value, AnyView, LeafNode, Prop};

const BLUE: ColorRgba = ColorRgba::rgb(10, 132, 255);
const ORANGE: ColorRgba = ColorRgba::rgb(255, 149, 0);

/// Square `nv.svg` overlay filling its parent dial.
fn overlay_svg(size: f32, build: impl Fn() -> SvgValue + 'static) -> AnyView {
    AnyView::new(
        LeafNode::new()
            .with(table_value::<SvgValue, _>(Prop::Derived(Box::new(build))))
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(0.0)
                    .width_px(size)
                    .height_px(size)
                    .pointer_events_none(),
            ),
    )
}

/// 19-dot hexagonal particle cluster (1 + 6 + 12) pulsing smoothly with `phase` and `aqi`.
pub(super) fn aqi_hex_dots(
    aqi: impl Fn() -> f32 + 'static,
    phase: impl Fn() -> f32 + 'static,
) -> AnyView {
    const BOX: f32 = 44.0;
    const STEP: f32 = 7.4;
    AnyView::new(
        LeafNode::new()
            .with(table_value::<SvgValue, _>(Prop::Derived(Box::new(move || {
                let theme = use_theme();
                let hc = theme.is_high_contrast();
                let ink = theme.text.primary;
                let p = phase() * TAU;
                let level = (aqi() / 300.0).clamp(0.0, 1.0);
                let mut shapes = Vec::with_capacity(19);
                for q in -2i32..=2 {
                    for r in -2i32..=2 {
                        if (q + r).abs() > 2 {
                            continue;
                        }
                        let fx = q as f32;
                        let fr = r as f32;
                        let x = BOX * 0.5 + STEP * (fx + fr * 0.5);
                        let y = BOX * 0.5 + STEP * (fr * 0.866_025_4);
                        let dist = ((x - BOX * 0.5).hypot(y - BOX * 0.5) / (STEP * 2.0)).clamp(0.0, 1.0);
                        let wave = 0.5 + 0.5 * (p - dist * 3.4 + fx * 0.55 - fr * 0.35).sin();
                        let radius = 1.65 + 1.05 * (0.35 + 0.65 * wave) * (0.75 + 0.25 * level);
                        let alpha = ((0.28 + 0.72 * wave) * (1.0 - 0.22 * dist) * 255.0).round() as u8;
                        let paint: Paint = if hc {
                            Paint::CURRENT_COLOR
                        } else {
                            ColorRgba::rgba(ink.r, ink.g, ink.b, alpha).into()
                        };
                        let dot = CircularArc::new((x, y), radius, 0.0, TAU).path();
                        shapes.push(VectorShape::filled(dot, paint));
                    }
                }
                SvgValue {
                    picture: Some(SvgPicture::new((0.0, 0.0, BOX, BOX), shapes)),
                    tint: hc.then(|| ink.into()),
                    mirror_directional: false,
                }
            }))))
            .style(TypedStyle::new().width_px(BOX).height_px(BOX).margin_bottom(10.0)),
    )
}

/// Subtle inner circular bezel with 4 inward cardinal ticks inside the Timer dial.
pub(super) fn timer_inner_bezel(size: f32) -> AnyView {
    overlay_svg(size, move || {
        let theme = use_theme();
        let hc = theme.is_high_contrast();
        let c = size * 0.5;
        let r = size * 0.375;
        let arc = CircularArc::new((c, c), r, -FRAC_PI_2, TAU);
        let paint: Paint = if hc { Paint::CURRENT_COLOR } else { theme.border.subtle.into() };
        let mut ticks = Vec::with_capacity(8);
        for t in [0.0, 0.25, 0.5, 0.75] {
            arc.push_tick(&mut ticks, t, -5.0, 0.0);
        }
        let shapes = vec![
            arc.stroke(1.4, paint),
            VectorShape::stroked(ticks, paint, 1.4),
        ];
        SvgValue {
            picture: Some(SvgPicture::new((0.0, 0.0, size, size), shapes)),
            tint: hc.then(|| theme.border.strong.into()),
            mirror_directional: false,
        }
    })
}

/// Sweeping satellite radar: translucent conic beam, alpha-fading blue pass arc, concentric
/// inner ring with soft radial glow, center blue dot, and orbiting satellite glyph.
pub(super) fn radar_sweep(size: f32, turn: impl Fn() -> f32 + 'static) -> AnyView {
    const SPAN_RAD: f32 = PI * 0.55;
    overlay_svg(size, move || {
        let theme = use_theme();
        let hc = theme.is_high_contrast();
        let c = size * 0.5;
        let outer_r = size * 0.5 - 2.75;
        let inner_r = size * 0.255;
        let head_angle = -FRAC_PI_2 + turn() * TAU;
        let tail_angle = head_angle - SPAN_RAD;
        // Stop the stroked pass arc just behind the satellite glyph so they stay cleanly separated.
        const SATELLITE_CLEARANCE_RAD: f32 = 0.17;
        let beam = CircularArc::new((c, c), outer_r, tail_angle, SPAN_RAD);
        let pass = CircularArc::new((c, c), outer_r, tail_angle, SPAN_RAD - SATELLITE_CLEARANCE_RAD);
        let mut shapes = Vec::with_capacity(8);

        if !hc {
            // 1. Soft radial glow around the center dot.
            let glow_grad = RadialGradient {
                cx: c,
                cy: c,
                r: inner_r * 1.45,
                fx: c,
                fy: c,
                fr: 0.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 56)),
                    GradientStop::new(0.65, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 20)),
                    GradientStop::new(1.0, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 0)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            };
            let glow_disk = CircularArc::new((c, c), inner_r * 1.45, 0.0, TAU).path();
            shapes.push(VectorShape::filled_gradient(glow_disk, glow_grad));

            // 2. Sweeping translucent radar wedge (`CircularArc::sector`).
            let p_tail = beam.point_at(0.0, 0.0);
            let p_head = beam.point_at(1.0, 0.0);
            let beam_grad = LinearGradient {
                x1: p_tail.0,
                y1: p_tail.1,
                x2: p_head.0,
                y2: p_head.1,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 0)),
                    GradientStop::new(0.6, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 28)),
                    GradientStop::new(1.0, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 64)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            };
            shapes.push(VectorShape::filled_gradient(beam.sector(0.0, outer_r), beam_grad));

            // 3. Alpha-fading solid blue pass arc (`CircularArc::stroke_gradient` preserving alpha).
            let arc_stops = [
                GradientStop::new(0.0, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 0)),
                GradientStop::new(0.45, ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 145)),
                GradientStop::new(1.0, BLUE),
            ];
            shapes.extend(pass.stroke_gradient(4.5, &arc_stops, 0.0, 1.0));
        } else {
            shapes.push(pass.stroke(4.5, Paint::CURRENT_COLOR));
        }

        // 4. Concentric inner blue ring and solid center dot.
        let ring_paint: Paint = if hc {
            Paint::CURRENT_COLOR
        } else {
            ColorRgba::rgba(BLUE.r, BLUE.g, BLUE.b, 115).into()
        };
        let core_paint: Paint = if hc { Paint::CURRENT_COLOR } else { BLUE.into() };
        shapes.push(CircularArc::new((c, c), inner_r, 0.0, TAU).stroke(3.2, ring_paint));
        shapes.push(VectorShape::filled(CircularArc::new((c, c), 7.5, 0.0, TAU).path(), core_paint));

        SvgValue {
            picture: Some(SvgPicture::new((0.0, 0.0, size, size), shapes)),
            tint: hc.then(|| theme.text.primary.into()),
            mirror_directional: false,
        }
    })
}

/// Animated slanted raindrops falling inside an inner circular clip behind the Rain reading.
pub(super) fn rain_drops(size: f32, phase: impl Fn() -> f32 + 'static) -> AnyView {
    // `(x_frac, y_offset, length)` distributed across the upper half above the umbrella.
    const DROPS: [(f32, f32, f32); 7] = [
        (0.32, 0.08, 6.5),
        (0.45, 0.42, 5.5),
        (0.58, 0.18, 7.0),
        (0.68, 0.62, 6.0),
        (0.39, 0.78, 5.0),
        (0.52, 0.90, 6.5),
        (0.63, 0.34, 5.0),
    ];
    overlay_svg(size, move || {
        let theme = use_theme();
        if theme.is_high_contrast() {
            // Omit decorative drops behind the numeral in forced-colors / high-contrast modes so
            // full-contrast strokes never strike through the reading.
            return SvgValue::default();
        }
        let p = phase();
        let c = size * 0.5;
        let clip_r = size * 0.36;
        let mut cmds = Vec::with_capacity(DROPS.len() * 2);
        for &(xf, y0, len) in &DROPS {
            let t = (y0 + p).fract();
            let y = size * (0.20 + t * 0.48);
            let x = size * xf - t * 4.5;
            cmds.push(VectorPathCmd::MoveTo(x, y));
            cmds.push(VectorPathCmd::LineTo(x - len * 0.24, y + len));
        }
        let paint: Paint = ColorRgba::rgba(110, 175, 240, 95).into();
        let drop_shape = VectorShape::stroked(cmds, paint, 1.35);
        let clip = SvgItem::Clip {
            path: CircularArc::new((c, c), clip_r, 0.0, TAU).path().into(),
            fill_rule: FillRule::NonZero,
            children: Arc::from([SvgItem::Shape(drop_shape)]),
        };
        SvgValue {
            picture: Some(SvgPicture::from_items((0.0, 0.0, size, size), vec![clip])),
            tint: None,
            mirror_directional: false,
        }
    })
}

/// Analog watch hands: orange hour & minute hands with a hollow orange center hub, plus a thin
/// dark sweeping second hand.
pub(super) fn clock_hands(size: f32, seconds: impl Fn() -> f32 + 'static) -> AnyView {
    overlay_svg(size, move || {
        let theme = use_theme();
        let hc = theme.is_high_contrast();
        let c = size * 0.5;
        let secs = seconds();
        // Base watchmaker pose: 10:10:25 + elapsed seconds.
        let total_s = 10.0 * 3600.0 + 10.0 * 60.0 + 25.0 + secs;
        let s_angle = -FRAC_PI_2 + (total_s % 60.0) / 60.0 * TAU;
        let m_angle = -FRAC_PI_2 + ((total_s / 60.0) % 60.0) / 60.0 * TAU;
        let h_angle = -FRAC_PI_2 + ((total_s / 3600.0) % 12.0) / 12.0 * TAU;
        let hand = |angle: f32, r0: f32, r1: f32| {
            let (s, co) = angle.sin_cos();
            vec![VectorPathCmd::MoveTo(c + r0 * co, c + r0 * s), VectorPathCmd::LineTo(c + r1 * co, c + r1 * s)]
        };
        let accent: Paint = if hc { Paint::CURRENT_COLOR } else { ORANGE.into() };
        let ink: Paint = if hc { Paint::CURRENT_COLOR } else { theme.text.primary.into() };
        // Start every hand outside the hub ring so the center stays genuinely transparent on any
        // surface or forced-colors palette without painting a fake background fill over the hands.
        let mut second_cmds = hand(s_angle, -7.0, -3.5);
        second_cmds.extend(hand(s_angle, 3.5, size * 0.39));
        let shapes = vec![
            VectorShape::stroked(hand(h_angle, 3.5, size * 0.22), accent, 3.2).with_stroke_cap(StrokeCap::Round),
            VectorShape::stroked(hand(m_angle, 3.5, size * 0.34), accent, 2.6).with_stroke_cap(StrokeCap::Round),
            VectorShape::stroked(second_cmds, ink, 1.1).with_stroke_cap(StrokeCap::Round),
            CircularArc::new((c, c), 3.2, 0.0, TAU).stroke(1.9, accent),
        ];
        SvgValue {
            picture: Some(SvgPicture::new((0.0, 0.0, size, size), shapes)),
            tint: hc.then(|| theme.text.primary.into()),
            mirror_directional: false,
        }
    })
}
