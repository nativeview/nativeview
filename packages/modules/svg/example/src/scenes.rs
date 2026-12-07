//! Single-source `SvgPicture` scene builders covering `currentColor` tinting, `EvenOdd` vs
//! `NonZero` fill rules, cubic/quadratic Beziers, SVG arcs, stroke caps/joins, transformed
//! geometry, and asymmetric directional RTL artwork.

use nativeview_abi::ColorRgba;
use nativeview_svg::{
    parse_svg_path_data, FillRule, Paint, StrokeCap, StrokeJoin, SvgPicture, VectorPathCmd,
    VectorShape,
};

use crate::state::{SceneParams, ShowcaseScene};

/// Logical SVG viewport width in CSS pixels.
pub const SVG_WIDTH: f32 = 640.0;
/// Logical SVG viewport height in CSS pixels.
pub const SVG_HEIGHT: f32 = 280.0;

const BASE_VB_W: f32 = 320.0;
const BASE_VB_H: f32 = 140.0;

/// Telemetry summary extracted from a built [`SvgPicture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneMetrics {
    pub shape_count: usize,
    pub cmd_count: usize,
    pub has_current_color: bool,
}

impl SceneMetrics {
    #[must_use]
    pub fn of(pic: &SvgPicture) -> Self {
        let shapes = pic.shapes();
        let cmd_count: usize = shapes.iter().map(|s| s.path.len()).sum();
        Self {
            shape_count: shapes.len(),
            cmd_count,
            has_current_color: pic.has_current_color(),
        }
    }
}

fn zoomed_view_box(zoom_scale: f32) -> (f32, f32, f32, f32) {
    let scale = zoom_scale.clamp(0.5, 2.0);
    let vw = BASE_VB_W / scale;
    let vh = BASE_VB_H / scale;
    let vx = (BASE_VB_W - vw) * 0.5;
    let vy = (BASE_VB_H - vh) * 0.5;
    (vx, vy, vw, vh)
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Vec<VectorPathCmd> {
    vec![
        VectorPathCmd::MoveTo(x, y),
        VectorPathCmd::LineTo(x + w, y),
        VectorPathCmd::LineTo(x + w, y + h),
        VectorPathCmd::LineTo(x, y + h),
        VectorPathCmd::Close,
    ]
}

fn push_polygon(out: &mut Vec<VectorPathCmd>, pts: &[(f32, f32)]) {
    let Some(&(x0, y0)) = pts.first() else {
        return;
    };
    out.push(VectorPathCmd::MoveTo(x0, y0));
    for &(x, y) in pts.iter().skip(1) {
        out.push(VectorPathCmd::LineTo(x, y));
    }
    out.push(VectorPathCmd::Close);
}

fn regular_star(cx: f32, cy: f32, outer_r: f32, inner_r: f32, points: usize) -> Vec<VectorPathCmd> {
    let mut pts = Vec::with_capacity(points * 2);
    let step = core::f32::consts::PI / (points as f32);
    for i in 0..(points * 2) {
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        let angle = -core::f32::consts::FRAC_PI_2 + (i as f32) * step;
        pts.push((cx + r * angle.cos(), cy + r * angle.sin()));
    }
    let mut cmds = Vec::with_capacity(pts.len() + 1);
    push_polygon(&mut cmds, &pts);
    cmds
}

fn circle_subpath(cx: f32, cy: f32, r: f32, clockwise: bool) -> Vec<VectorPathCmd> {
    let sweep = if clockwise { 1 } else { 0 };
    let d = format!(
        "M {} {} A {} {} 0 1 {} {} {} A {} {} 0 1 {} {} {} Z",
        cx - r,
        cy,
        r,
        r,
        sweep,
        cx + r,
        cy,
        r,
        r,
        sweep,
        cx - r,
        cy
    );
    parse_svg_path_data(&d)
}

fn build_icons_tint_shapes() -> Vec<VectorShape> {
    let fixed_gold = ColorRgba::rgb(250, 204, 21);
    let fixed_coral = ColorRgba::rgb(244, 63, 94);
    let fixed_slate = ColorRgba::rgb(148, 163, 184);

    let mut shapes = Vec::with_capacity(10);

    // 1. Tinted shield emblem with translucent currentColor wash + crisp white check + fixed gold star
    let shield_path = parse_svg_path_data(
        "M 56 20 L 92 32 L 92 66 C 92 94 74 110 56 118 C 38 110 20 94 20 66 L 20 32 Z",
    );
    shapes.push(
        VectorShape::filled(shield_path, Paint::CurrentColor { alpha: 110 })
            .with_stroke(Paint::CURRENT_COLOR, 3.0)
            .with_stroke_join(StrokeJoin::Round),
    );
    shapes.push(
        VectorShape::stroked(
            parse_svg_path_data("M 38 66 L 51 80 L 76 50"),
            Paint::CURRENT_COLOR,
            5.5,
        )
        .with_stroke_cap(StrokeCap::Round)
        .with_stroke_join(StrokeJoin::Round),
    );
    shapes.push(VectorShape::filled(regular_star(86.0, 26.0, 11.0, 4.8, 5), fixed_gold));

    // 2. Center vector bell / spark icon using SVG elliptical arcs + fixed coral badge dot
    let bell_body = parse_svg_path_data(
        "M 160 24 A 26 26 0 0 1 186 50 L 186 78 L 196 92 L 124 92 L 134 78 L 134 50 A 26 26 0 0 1 160 24 Z",
    );
    shapes.push(
        VectorShape::filled(bell_body, Paint::CURRENT_COLOR)
            .with_stroke(Paint::CurrentColor { alpha: 180 }, 2.0),
    );
    let clapper = parse_svg_path_data("M 148 98 A 12 12 0 0 0 172 98 Z");
    shapes.push(VectorShape::filled(clapper, Paint::CurrentColor { alpha: 185 }));
    shapes.push(VectorShape::filled(circle_subpath(186.0, 34.0, 9.0, true), fixed_coral));

    // 3. Right sliders / equalizer icon mixing fixed track bars and currentColor knobs
    for (idx, (y, knob_x)) in [(38.0, 244.0), (70.0, 276.0), (102.0, 256.0)]
        .into_iter()
        .enumerate()
    {
        shapes.push(
            VectorShape::stroked(
                vec![VectorPathCmd::MoveTo(224.0, y), VectorPathCmd::LineTo(298.0, y)],
                fixed_slate,
                4.0,
            )
            .with_stroke_cap(StrokeCap::Round),
        );
        let fill = if idx == 1 {
            Paint::Color(fixed_gold)
        } else {
            Paint::CURRENT_COLOR
        };
        shapes.push(
            VectorShape::filled(circle_subpath(knob_x, y, 8.5, true), fill)
                .with_stroke(ColorRgba::rgb(15, 23, 42), 2.0),
        );
    }

    shapes
}

fn build_bezier_fill_rules_shapes() -> Vec<VectorShape> {
    let fixed_amber = ColorRgba::rgb(251, 191, 36);
    let fixed_rose = ColorRgba::rgb(244, 63, 94);
    let fixed_indigo = ColorRgba::rgb(129, 140, 248);

    let mut shapes = Vec::with_capacity(9);

    // 1. Left: concentric EvenOdd compound donut (hollow punched interior)
    let mut even_odd_ring = circle_subpath(58.0, 70.0, 38.0, true);
    even_odd_ring.extend(circle_subpath(58.0, 70.0, 19.0, true));
    shapes.push(
        VectorShape::filled(even_odd_ring, Paint::CURRENT_COLOR)
            .with_fill_rule(FillRule::EvenOdd)
            .with_stroke(fixed_amber, 2.5),
    );

    // 2. Center: overlapping NonZero compound star + ring (solid interior)
    let mut non_zero_ring = circle_subpath(152.0, 70.0, 36.0, true);
    non_zero_ring.extend(circle_subpath(152.0, 70.0, 18.0, true));
    shapes.push(
        VectorShape::filled(non_zero_ring, Paint::CurrentColor { alpha: 175 })
            .with_fill_rule(FillRule::NonZero)
            .with_stroke(fixed_indigo, 2.5),
    );
    shapes.push(
        VectorShape::filled(regular_star(152.0, 70.0, 24.0, 10.0, 6), fixed_amber)
            .with_fill_rule(FillRule::EvenOdd),
    );

    // 3. Right: CubicTo & QuadTo Bezier ribbons + all 3 StrokeCap & StrokeJoin combinations
    let cubic_ribbon = vec![
        VectorPathCmd::MoveTo(212.0, 42.0),
        VectorPathCmd::CubicTo(234.0, 8.0, 268.0, 76.0, 298.0, 34.0),
    ];
    shapes.push(
        VectorShape::stroked(cubic_ribbon, Paint::CURRENT_COLOR, 6.0)
            .with_stroke_cap(StrokeCap::Round)
            .with_stroke_join(StrokeJoin::Round),
    );

    let quad_ribbon = vec![
        VectorPathCmd::MoveTo(212.0, 72.0),
        VectorPathCmd::QuadTo(255.0, 34.0, 298.0, 72.0),
    ];
    shapes.push(
        VectorShape::stroked(quad_ribbon, fixed_rose, 5.5)
            .with_stroke_cap(StrokeCap::Butt)
            .with_stroke_join(StrokeJoin::Miter),
    );

    let zigzag = vec![
        VectorPathCmd::MoveTo(214.0, 114.0),
        VectorPathCmd::LineTo(238.0, 92.0),
        VectorPathCmd::LineTo(260.0, 116.0),
        VectorPathCmd::LineTo(286.0, 92.0),
        VectorPathCmd::LineTo(302.0, 110.0),
    ];
    shapes.push(
        VectorShape::stroked(zigzag, fixed_amber, 5.0)
            .with_stroke_cap(StrokeCap::Square)
            .with_stroke_join(StrokeJoin::Bevel),
    );

    shapes
}

fn build_transforms_clip_shapes() -> Vec<VectorShape> {
    let fixed_cyan = ColorRgba::rgb(34, 211, 238);
    let fixed_violet = ColorRgba::rgb(167, 139, 250);
    let mask_bg = ColorRgba::rgba(15, 23, 42, 225);

    let mut shapes = Vec::with_capacity(14);

    // Diagonal vector lattice inside the viewport
    for idx in 0..7 {
        let offset = (idx as f32) * 44.0 - 20.0;
        shapes.push(
            VectorShape::stroked(
                vec![
                    VectorPathCmd::MoveTo(offset, 130.0),
                    VectorPathCmd::LineTo(offset + 110.0, 10.0),
                ],
                Paint::CurrentColor { alpha: 95 },
                3.0,
            )
            .with_stroke_cap(StrokeCap::Butt),
        );
    }

    // Rotated geometric compass diamonds (explicit 2D affine rotation around (160, 70))
    let (cx, cy) = (160.0f32, 70.0f32);
    for (angle, (rx, ry), paint) in [
        (0.0f32, (58.0, 22.0), Paint::CURRENT_COLOR),
        (core::f32::consts::FRAC_PI_4, (54.0, 18.0), Paint::Color(fixed_violet)),
        (core::f32::consts::FRAC_PI_2, (58.0, 22.0), Paint::Color(fixed_cyan)),
        (3.0 * core::f32::consts::FRAC_PI_4, (54.0, 18.0), Paint::CurrentColor { alpha: 165 }),
    ] {
        let (sin_a, cos_a) = angle.sin_cos();
        let raw = [(rx, 0.0), (0.0, ry), (-rx, 0.0), (0.0, -ry)];
        let rotated: Vec<(f32, f32)> = raw
            .into_iter()
            .map(|(px, py)| (cx + px * cos_a - py * sin_a, cy + px * sin_a + py * cos_a))
            .collect();
        let mut cmds = Vec::with_capacity(5);
        push_polygon(&mut cmds, &rotated);
        shapes.push(
            VectorShape::filled(cmds, paint)
                .with_stroke(ColorRgba::rgb(15, 23, 42), 1.5)
                .with_stroke_join(StrokeJoin::Miter),
        );
    }

    // EvenOdd aperture clip frame masking outer corners around a circular lens
    let mut aperture = rect_path(12.0, 10.0, 296.0, 120.0);
    aperture.extend(circle_subpath(cx, cy, 52.0, true));
    shapes.push(
        VectorShape::filled(aperture, mask_bg)
            .with_fill_rule(FillRule::EvenOdd)
            .with_stroke(Paint::CURRENT_COLOR, 2.5),
    );
    shapes.push(VectorShape::filled(circle_subpath(cx, cy, 10.0, true), ColorRgba::rgb(250, 204, 21)));

    shapes
}

fn build_rtl_mirroring_shapes() -> Vec<VectorShape> {
    let fixed_amber = ColorRgba::rgb(250, 204, 21);
    let fixed_slate = ColorRgba::rgba(148, 163, 184, 110);

    let mut shapes = Vec::with_capacity(6);

    // Heavy left-anchored directional arrow block (`x: 20..124`) so LTR vs RTL flip is unmistakable.
    let arrow = parse_svg_path_data(
        "M 22 44 L 84 44 L 84 22 L 134 70 L 84 118 L 84 96 L 22 96 Z",
    );
    shapes.push(
        VectorShape::filled(arrow, Paint::CURRENT_COLOR)
            .with_stroke(fixed_amber, 3.0)
            .with_stroke_join(StrokeJoin::Round),
    );

    // Three stepped directional progress bars anchored on the left side (`x: 24..116`).
    shapes.push(VectorShape::filled(rect_path(24.0, 16.0, 56.0, 12.0), fixed_amber));
    shapes.push(VectorShape::filled(rect_path(24.0, 112.0, 44.0, 12.0), Paint::CurrentColor { alpha: 185 }));

    // Light trailing marker on the far right (`x: 276..292`) for visual balance without offsetting centroid.
    shapes.push(VectorShape::stroked(circle_subpath(284.0, 70.0, 7.0, true), fixed_slate, 2.0));

    shapes
}

/// Builds the immutable [`SvgPicture`] for `params` (single-sourced across Skia and Web).
#[must_use]
pub fn build_showcase_picture(params: &SceneParams) -> SvgPicture {
    let shapes = match params.scene {
        ShowcaseScene::IconsTint => build_icons_tint_shapes(),
        ShowcaseScene::BezierFillRules => build_bezier_fill_rules_shapes(),
        ShowcaseScene::TransformsClip => build_transforms_clip_shapes(),
        ShowcaseScene::RtlMirroring => build_rtl_mirroring_shapes(),
    };
    SvgPicture::new(zoomed_view_box(params.zoom_scale()), shapes)
}
