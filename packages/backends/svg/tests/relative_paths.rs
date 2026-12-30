//! Relative SVG coordinates round at each addition. Compare equivalent authorings after export.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;

use std::fmt::Write;

use border_support::{Case, alpha_deltas};
use nativeview_tables::shape::{BoxShape, ShapeCmd};

/// Ignore minor rasterization differences at the clip boundary. A detached pen
/// or a missing concave joint leaves a cluster of substantially different pixels.
fn compare(relative: &BoxShape, reference: &BoxShape, errors: &mut Vec<(String, usize, usize)>, path: &str) {
    for side in 0..4 {
        let mut widths = [1.; 4];
        widths[side] = 24.;
        let render = |s: &BoxShape| Case::shape(160., 160., s.clone(), widths).shoot();
        let bad = alpha_deltas(&render(relative), &render(reference)).filter(|&d| d > 60).count();
        if bad > 8 {
            errors.push((path.to_owned(), side, bad));
        }
    }
}

fn circle(degrees: f64, direction: f64) -> String {
    // Author the circle in hundredths. Its four displacements sum to exactly zero.
    let at = |i: usize, t: f64| {
        let (s, c) = (degrees.to_radians() + direction * i as f64 * std::f64::consts::FRAC_PI_2).sin_cos();
        let coord = |v: f64| (8000. * (1. + v)).round() / 100.;
        (coord(c - direction * t * s), coord(s + direction * t * c))
    };
    let k = 4. / 3. * std::f64::consts::FRAC_PI_8.tan();
    let mut path = format!("m{} {}", at(0, 0.).0, at(0, 0.).1);
    for i in 0..4 {
        let (x, y) = at(i, 0.);
        path.push('c');
        for (u, v) in [at(i, k), at(i + 1, -k), at(i + 1, 0.)] {
            write!(path, "{:.2} {:.2} ", u - x, v - y).expect("write path");
        }
    }
    path.push('z');
    path
}

#[test]
fn relative_circles_close_without_spikes() {
    let (mut gaps, mut errors) = (0, Vec::new());
    for i in 0..60 {
        for dir in [1., -1.] {
            // At 159.9° counterclockwise the last chord crosses the first
            // by a few millionths of a pixel unless the endpoints coincide.
            let path = circle(6.1 * f64::from(i) + 1.3, dir);
            let shape = BoxShape::from_svg_path(&path);
            let BoxShape::Path(p) = &shape else { panic!("{path}") };
            let mut cmds = p.cmds.to_vec();
            let ShapeCmd::MoveTo(sx, sy) = cmds[0] else {
                panic!("{path}")
            };
            let ShapeCmd::CubicTo { x, y, .. } = &mut cmds[4] else {
                panic!("{path}")
            };
            if (*x, *y) != (sx, sy) {
                gaps += 4;
            }
            (*x, *y) = (sx, sy);
            compare(&shape, &BoxShape::path_with_rule(cmds, p.fill_rule), &mut errors, &path);
        }
    }
    eprintln!("{} failures in 480 circles ({gaps} with rounding gaps)", errors.len());
    assert!(errors.is_empty(), "{:?}", errors.first());
}

#[test]
fn relative_pluses_keep_axis_pens_and_concave_joins() {
    let mut seed = 7u32;
    let mut coord = |lo, hi| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        lo + ((seed >> 8) as i32).rem_euclid(hi - lo)
    };
    let mut axes = || {
        [
            coord(10, 400),
            coord(4000, 6000),
            coord(9000, 11000),
            coord(15000, 15900),
        ]
    };
    let mut errors = Vec::new();
    for _ in 0..40 {
        let ([a, b, c, d], [e, f, g, h]) = (axes(), axes());
        let mut vertices = [
            (b, e),
            (c, e),
            (c, f),
            (d, f),
            (d, g),
            (c, g),
            (c, h),
            (b, h),
            (b, g),
            (a, g),
            (a, f),
            (b, f),
        ];
        for _ in 0..vertices.len() {
            let (mut x, mut y) = vertices[0];
            let px = |n: i32| f64::from(n) / 100.;
            let mut rel = format!("m{} {}", px(x), px(y));
            let mut abs = format!("M{} {}", px(x), px(y));
            for &(u, v) in &vertices[1..] {
                if x == u {
                    write!(rel, "v{}", px(v - y)).expect("write path");
                } else {
                    write!(rel, "h{}", px(u - x)).expect("write path");
                }
                write!(abs, "L{} {}", px(u), px(v)).expect("write path");
                (x, y) = (u, v);
            }
            rel.push('z');
            abs.push('Z');
            compare(
                &BoxShape::from_svg_path(&rel),
                &BoxShape::from_svg_path(&abs),
                &mut errors,
                &rel,
            );
            vertices.rotate_left(1);
        }
    }
    eprintln!("{} failures in 1920 pluses", errors.len());
    assert!(errors.is_empty(), "{:?}", errors.first());
}

#[test]
fn a_micro_segment_at_a_reflex_corner_preserves_the_joint() {
    // Split the L's elbow, including when it lies on the closepath seam.
    for d in [
        "M0 0H50V50l0.00002 -0.00001L100 50V100H0Z",
        "M50 50H100V100H0V0H50L50.00002 49.99999Z",
    ] {
        let w = [18., 24., 1., 1.];
        let reference = Case::shape(100., 100., border_support::l_shape(), w).shoot();
        let actual = Case::shape(100., 100., BoxShape::from_svg_path(d), w).shoot();
        assert_eq!(border_support::difference(&actual, &reference), 0);
        assert_eq!(actual.alpha(42, 57), 255);
    }
}
