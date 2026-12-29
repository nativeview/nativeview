use super::*;

/// Samples every cubic at several `t` and returns the worst distance from the circle.
fn max_radial_error(cmds: &[VectorPathCmd], start: (f32, f32), c: (f64, f64), r: f64) -> f64 {
    let mut p0 = (f64::from(start.0), f64::from(start.1));
    let mut worst = 0.0f64;
    for cmd in cmds {
        let VectorPathCmd::CubicTo(x1, y1, x2, y2, x, y) = *cmd else { continue };
        let (p1, p2, p3) = (
            (f64::from(x1), f64::from(y1)),
            (f64::from(x2), f64::from(y2)),
            (f64::from(x), f64::from(y)),
        );
        for i in 0..=16 {
            let t = f64::from(i) / 16.0;
            let u = 1.0 - t;
            let bx = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
            let by = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
            worst = worst.max(((bx - c.0).hypot(by - c.1) - r).abs());
        }
        p0 = p3;
    }
    worst
}

#[test]
fn quarter_half_and_full_arcs_stay_on_the_circle_and_end_exactly() {
    // Quarter: (10,0) -> (0,10) around the origin, sweep = positive angle direction.
    let mut out = Vec::new();
    push_arc(&mut out, (10.0, 0.0), (10.0, 10.0), 0.0, false, true, (0.0, 10.0));
    assert_eq!(out.len(), 1);
    assert!(matches!(out[0], VectorPathCmd::CubicTo(_, _, _, _, x, y) if x == 0.0 && y == 10.0));
    assert!(max_radial_error(&out, (10.0, 0.0), (0.0, 0.0), 10.0) < 10.0 * 3e-4);

    // Same endpoints, large arc: the 270° way round in 3 segments, same circle.
    out.clear();
    push_arc(&mut out, (10.0, 0.0), (10.0, 10.0), 0.0, true, false, (0.0, 10.0));
    assert_eq!(out.len(), 3);
    assert!(max_radial_error(&out, (10.0, 0.0), (0.0, 0.0), 10.0) < 10.0 * 3e-4);

    // Full ellipse = two half arcs = 4 cubics plus MoveTo/Close.
    out.clear();
    push_ellipse(&mut out, 12.0, 12.0, 10.0, 10.0);
    assert_eq!(out.len(), 6);
    assert_eq!(out[0], VectorPathCmd::MoveTo(22.0, 12.0));
    assert_eq!(out[5], VectorPathCmd::Close);
    assert!(max_radial_error(&out[1..5], (22.0, 12.0), (12.0, 12.0), 10.0) < 10.0 * 3e-4);
}

#[test]
fn sweep_flag_picks_the_side_and_small_radii_scale_up() {
    // Radius 1 cannot span 10 units: scaled to the half-chord (5), center at the midpoint.
    let mut positive = Vec::new();
    push_arc(&mut positive, (0.0, 0.0), (1.0, 1.0), 0.0, false, true, (10.0, 0.0));
    assert_eq!(positive.len(), 2);
    assert!(max_radial_error(&positive, (0.0, 0.0), (5.0, 0.0), 5.0) < 5.0 * 3e-4);
    let mut negative = Vec::new();
    push_arc(&mut negative, (0.0, 0.0), (1.0, 1.0), 0.0, false, false, (10.0, 0.0));
    // y grows downwards: sweep=1 (positive angles) runs clockwise on screen over the top
    // (y = -5), sweep=0 under the bottom (y = +5).
    let mid_y = |c: &[VectorPathCmd]| match c[0] {
        VectorPathCmd::CubicTo(_, _, _, _, _, y) => y,
        _ => f32::NAN,
    };
    assert!(mid_y(&positive) < -4.9 && mid_y(&negative) > 4.9);
}

#[test]
fn rotated_ellipse_and_degenerate_inputs() {
    let mut out = Vec::new();
    push_arc(&mut out, (3.0, 3.0), (5.0, 5.0), 0.0, false, true, (3.0, 3.0));
    assert!(out.is_empty(), "identical endpoints draw nothing");
    push_arc(&mut out, (0.0, 0.0), (0.0, 5.0), 0.0, false, true, (4.0, 4.0));
    assert_eq!(out, [VectorPathCmd::LineTo(4.0, 4.0)], "zero radius is a line");
    out.clear();
    push_arc(&mut out, (0.0, 0.0), (f32::NAN, 5.0), 0.0, false, true, (4.0, 4.0));
    assert_eq!(out, [VectorPathCmd::LineTo(4.0, 4.0)]);
    out.clear();
    // A 90°-rotated 10x5 ellipse is a 5x10 one: the half arc from top to bottom spans y.
    push_arc(&mut out, (0.0, -10.0), (10.0, 5.0), 90.0, false, true, (0.0, 10.0));
    let VectorPathCmd::CubicTo(.., ex, ey) = *out.last().unwrap() else { panic!() };
    assert_eq!((ex, ey), (0.0, 10.0));
    for cmd in &out {
        let VectorPathCmd::CubicTo(_, _, _, _, x, y) = *cmd else { panic!() };
        let (nx, ny) = (f64::from(x) / 5.0, f64::from(y) / 10.0);
        assert!((nx.hypot(ny) - 1.0).abs() < 1e-3, "({x}, {y}) off the rotated ellipse");
    }
}

const RED: ColorRgba = ColorRgba::rgb(255, 0, 0);
const BLUE: ColorRgba = ColorRgba::rgb(0, 0, 255);

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
}

fn end(path: &[VectorPathCmd]) -> (f32, f32) {
    path.iter()
        .rev()
        .find_map(|c| match *c {
            VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) | VectorPathCmd::CubicTo(.., x, y) => Some((x, y)),
            _ => None,
        })
        .expect("a point")
}

#[test]
fn circular_arcs_run_clockwise_and_stay_on_the_circle() {
    use core::f32::consts::{PI, TAU};
    let half = CircularArc::new((50.0, 50.0), 40.0, 0.0, PI);
    assert!(near(half.point_at(0.0, 0.0), (90.0, 50.0)));
    assert!(near(half.point_at(0.5, 0.0), (50.0, 90.0)), "down is clockwise on screen");
    assert!(near(half.point_at(1.0, -10.0), (20.0, 50.0)));
    for sweep in [0.01, -1.0, PI * 1.5, TAU, -TAU] {
        let arc = CircularArc::new((50.0, 50.0), 40.0, 0.7, sweep);
        let path = arc.path();
        assert!(near(end(&path), arc.point_at(1.0, 0.0)), "sweep {sweep}");
        assert!(max_radial_error(&path[1..], arc.point_at(0.0, 0.0), (50.0, 50.0), 40.0) < 40.0 * 3e-4);
        assert_eq!(path.last() == Some(&VectorPathCmd::Close), arc.is_closed(), "sweep {sweep}");
    }
    assert_eq!(CircularArc::new((0.0, 0.0), 1.0, 0.0, 20.0).sweep_rad, TAU);
}

#[test]
fn circular_arcs_without_size_are_dots_or_nothing() {
    let dot = CircularArc::new((10.0, 10.0), 5.0, 0.0, 0.0).path();
    assert_eq!(dot.len(), 2);
    assert!((end(&dot).0 - 15.0).abs() <= DOT_LENGTH * 1.1);
    for (r, start, sweep) in [
        (0.0, 0.0, 1.0),
        (-3.0, 0.0, 1.0),
        (f32::NAN, 0.0, 1.0),
        (f32::INFINITY, 0.0, 1.0),
        (5.0, f32::NAN, 1.0),
        (5.0, 0.0, f32::NEG_INFINITY),
    ] {
        let arc = CircularArc::new((0.0, 0.0), r, start, sweep);
        assert!(arc.path().is_empty(), "{arc:?}");
        assert!(arc.stroke_gradient(2.0, &[GradientStop::new(0.0, RED)], 0.0, 1.0).is_empty());
    }
}

#[test]
fn slices_run_both_ways() {
    let arc = CircularArc::new((0.0, 0.0), 10.0, 1.0, 3.0);
    let back = arc.slice(0.5, 0.25);
    assert!(back.sweep_rad < 0.0);
    assert!(near(back.point_at(0.0, 0.0), arc.point_at(0.5, 0.0)));
    assert!(near(end(&back.path()), arc.point_at(0.25, 0.0)));
}

#[test]
fn stops_interpolate_hold_and_jump() {
    let stops = [GradientStop::new(0.25, RED), GradientStop::new(0.75, BLUE)];
    assert_eq!((GradientStop::sample(&stops, 0.0), GradientStop::sample(&stops, 1.0)), (RED, BLUE));
    let mid = GradientStop::sample(&stops, 0.5);
    assert!(mid.r.abs_diff(128) <= 1 && mid.b.abs_diff(128) <= 1, "{mid:?}");
    assert!(GradientStop::sample(&stops, 0.3).r > 200, "near the first stop");
    assert_eq!(GradientStop::sample(&[], 0.5), ColorRgba::TRANSPARENT);
    let hard = [GradientStop::new(0.0, RED), GradientStop::new(0.5, RED), GradientStop::new(0.5, BLUE)];
    assert_eq!((GradientStop::sample(&hard, 0.49), GradientStop::sample(&hard, 0.5)), (RED, BLUE));
}

fn ramp(shape: &VectorShape) -> &[GradientStop] {
    shape.stroke_gradient.as_ref().expect("a gradient").stops()
}

#[test]
fn a_gradient_part_keeps_the_colors_of_the_whole_arc() {
    let arc = CircularArc::new((0.0, 0.0), 50.0, 0.0, 3.0);
    let stops = [GradientStop::new(0.0, RED), GradientStop::new(1.0, BLUE)];
    for (from, to) in [(0.0, 1.0), (0.5, 1.0), (0.9, 0.2)] {
        let shapes = arc.stroke_gradient(4.0, &stops, from, to);
        assert!(shapes.len() <= 9, "{} shapes", shapes.len());
        for shape in &shapes {
            let ramp = ramp(shape);
            assert!(ramp.windows(2).all(|w| w[0].offset <= w[1].offset));
            assert!((2..=MAX_SVG_GRADIENT_STOPS).contains(&ramp.len()));
            assert!(ramp.iter().all(|s| s.color.a == 255));
            // The middle of the slice has the color of its place on the whole arc.
            let mid = GradientStop::sample(ramp, 0.5);
            assert!(mid.r > 0 || to == 1.0);
        }
        let first = GradientStop::sample(ramp(&shapes[0]), 0.0);
        let want = GradientStop::sample(&stops, from);
        assert!(first.r.abs_diff(want.r) < 12, "from {from}: {first:?} {want:?}");
    }
}

#[test]
fn neighboring_gradient_shapes_agree_where_they_overlap() {
    let arc = CircularArc::new((0.0, 0.0), 40.0, 0.0, 4.7);
    let stops = [GradientStop::new(0.0, RED), GradientStop::new(1.0, BLUE)];
    let shapes = arc.stroke_gradient(10.0, &stops, 0.0, 1.0);
    let n = shapes.len() as f32;
    for (i, pair) in shapes.windows(2).enumerate() {
        let p = arc.point_at((i + 1) as f32 / n, 0.0);
        let at = |s: &VectorShape| {
            let Some(crate::Gradient::Linear(g)) = &s.stroke_gradient else { panic!() };
            let (dx, dy) = (g.x2 - g.x1, g.y2 - g.y1);
            GradientStop::sample(&g.stops, ((p.0 - g.x1) * dx + (p.1 - g.y1) * dy) / (dx * dx + dy * dy))
        };
        let (a, b) = (at(&pair[0]), at(&pair[1]));
        assert!(a.r.abs_diff(b.r) <= 3 && a.b.abs_diff(b.b) <= 3, "joint {i}: {a:?} {b:?}");
    }
}

#[test]
fn a_closed_gradient_ring_ends_in_a_straight_seam_and_stops_stay_sharp() {
    let ring = CircularArc::new((0.0, 0.0), 40.0, 0.0, core::f32::consts::TAU);
    let stops = [GradientStop::new(0.0, RED), GradientStop::new(0.5, RED), GradientStop::new(0.5, BLUE)];
    let shapes = ring.stroke_gradient(10.0, &stops, 0.0, 1.0);
    let caps: Vec<_> = shapes.iter().map(|s| s.stroke_cap).collect();
    assert_eq!((caps[0], caps[caps.len() - 1]), (StrokeCap::Butt, StrokeCap::Butt));
    assert!(caps[1..caps.len() - 1].iter().all(|c| *c == StrokeCap::Round));
    let jumps = shapes.iter().flat_map(|s| ramp(s).windows(2)).filter(|w| w[0].offset == w[1].offset && w[0].color != w[1].color);
    assert!(jumps.count() >= 1);
    let open = ring.stroke_gradient(10.0, &stops, 0.0, 0.4);
    assert!(open.iter().all(|s| s.stroke_cap == StrokeCap::Round));
}

#[test]
fn marks_reach_both_ends_of_an_open_arc_and_never_double_on_a_circle() {
    let open = CircularArc::new((0.0, 0.0), 10.0, 0.0, 3.0);
    assert_eq!(open.marks(5).collect::<Vec<_>>(), [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!(open.marks(1).collect::<Vec<_>>(), [0.0]);
    assert_eq!(open.marks(0).count(), 0);
    let ring = CircularArc::new((0.0, 0.0), 10.0, 0.0, core::f32::consts::TAU);
    assert_eq!(ring.marks(4).collect::<Vec<_>>(), [0.0, 0.25, 0.5, 0.75]);
    let mut tick = Vec::new();
    open.push_tick(&mut tick, 0.0, -2.0, 2.0);
    assert_eq!(tick, [VectorPathCmd::MoveTo(8.0, 0.0), VectorPathCmd::LineTo(12.0, 0.0)]);
}

#[test]
fn sector_builds_wedges_annuli_closed_rings_and_rejects_degenerate_inputs() {
    use core::f32::consts::{FRAC_PI_2, TAU};
    // Pie wedge: MoveTo(center), LineTo(outer start), cubics on r=30, Close.
    let wedge = CircularArc::new((50.0, 50.0), 40.0, 0.0, FRAC_PI_2).sector(0.0, 30.0);
    assert_eq!(wedge[0], VectorPathCmd::MoveTo(50.0, 50.0));
    assert_eq!(wedge[1], VectorPathCmd::LineTo(80.0, 50.0));
    assert_eq!(wedge.last(), Some(&VectorPathCmd::Close));
    assert!(max_radial_error(&wedge[2..wedge.len() - 1], (80.0, 50.0), (50.0, 50.0), 30.0) < 30.0 * 3e-4);

    // Annular sector: outer arc + LineTo inner end + reversed inner arc + Close.
    let annulus = CircularArc::new((50.0, 50.0), 40.0, 0.0, FRAC_PI_2).sector(12.0, 30.0);
    assert_eq!(annulus[0], VectorPathCmd::MoveTo(80.0, 50.0));
    assert_eq!(annulus.last(), Some(&VectorPathCmd::Close));
    let join = annulus
        .iter()
        .position(|c| matches!(c, VectorPathCmd::LineTo(..)))
        .expect("radial join to inner arc");
    assert!(max_radial_error(&annulus[1..join], (80.0, 50.0), (50.0, 50.0), 30.0) < 30.0 * 3e-4);
    let VectorPathCmd::LineTo(ix, iy) = annulus[join] else { unreachable!() };
    assert!(max_radial_error(&annulus[join + 1..annulus.len() - 1], (ix, iy), (50.0, 50.0), 12.0) < 12.0 * 3e-4);
    // Negative sweep also produces a closed wedge staying on the circle.
    let rev = CircularArc::new((50.0, 50.0), 40.0, 0.0, -FRAC_PI_2).sector(0.0, 30.0);
    assert_eq!(rev.last(), Some(&VectorPathCmd::Close));
    assert!(max_radial_error(&rev[2..rev.len() - 1], (80.0, 50.0), (50.0, 50.0), 30.0) < 30.0 * 3e-4);

    // Closed annulus has two MoveTo/Close contours (outer + reversed inner hole).
    let closed_ring = CircularArc::new((50.0, 50.0), 40.0, 0.0, TAU).sector(12.0, 30.0);
    assert_eq!(closed_ring.iter().filter(|c| matches!(c, VectorPathCmd::MoveTo(..))).count(), 2);
    assert_eq!(closed_ring.iter().filter(|c| matches!(c, VectorPathCmd::Close)).count(), 2);

    // Degenerate or non-finite inputs return empty.
    let arc = CircularArc::new((50.0, 50.0), 40.0, 0.0, FRAC_PI_2);
    for (i, o) in [(30.0, 30.0), (30.0, 10.0), (f32::NAN, 30.0), (0.0, f32::INFINITY)] {
        assert!(arc.sector(i, o).is_empty(), "({i}, {o})");
    }
    assert!(CircularArc::new((50.0, 50.0), 40.0, 0.0, 0.0).sector(0.0, 30.0).is_empty());
}

#[test]
fn translucent_stroke_gradient_preserves_alpha_without_overlap() {
    let fade = [
        GradientStop::new(0.0, ColorRgba::rgba(10, 132, 255, 0)),
        GradientStop::new(1.0, ColorRgba::rgba(10, 132, 255, 255)),
    ];
    // <= 126° (2.2 rad): single stroked chord gradient with round caps and preserved stop alpha.
    let short = CircularArc::new((50.0, 50.0), 40.0, 0.0, 1.9);
    let shapes = short.stroke_gradient(8.0, &fade, 0.0, 1.0);
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0].stroke_cap, StrokeCap::Round);
    let stops = ramp(&shapes[0]);
    assert!(stops.first().unwrap().color.a <= 32, "start stays translucent: {:?}", stops.first());
    assert!(stops.last().unwrap().color.a >= 240, "end reaches opaque: {:?}", stops.last());

    // > 126°: non-overlapping Butt-capped slices + semicircular filled endcaps (only opaque ends).
    let wide = CircularArc::new((50.0, 50.0), 40.0, 0.0, 4.2);
    let wide_shapes = wide.stroke_gradient(8.0, &fade, 0.0, 1.0);
    let stroked: Vec<_> = wide_shapes.iter().filter(|s| s.stroke_gradient.is_some()).collect();
    let caps: Vec<_> = wide_shapes.iter().filter(|s| s.fill.is_some()).collect();
    assert!(stroked.len() >= 3);
    assert!(stroked.iter().all(|s| s.stroke_cap == StrokeCap::Butt));
    assert!(ramp(stroked[0]).iter().any(|s| s.color.a < 255), "alpha preserved in wide slices");
    // Start has a=0 (skipped), end has a=255 (1 filled semicircle cap).
    assert_eq!(caps.len(), 1);
    assert_eq!(caps[0].fill, Some(Paint::Color(ColorRgba::rgba(10, 132, 255, 255))));
}

#[test]
fn circle_path_produces_closed_four_cubic_circle_and_guards_degenerate_inputs() {
    assert!(circle_path(0.0, 0.0, 0.0).is_empty());
    assert!(circle_path(0.0, 0.0, -5.0).is_empty());
    assert!(circle_path(f32::NAN, 0.0, 10.0).is_empty());
    assert!(circle_path(0.0, f32::INFINITY, 10.0).is_empty());

    let cmds = circle_path(12.0, -8.0, 20.0);
    assert_eq!(cmds.len(), 6);
    assert_eq!(cmds[0], VectorPathCmd::MoveTo(32.0, -8.0));
    assert_eq!(cmds[5], VectorPathCmd::Close);
    assert!(max_radial_error(&cmds[1..5], (32.0, -8.0), (12.0, -8.0), 20.0) < 0.01);
}
