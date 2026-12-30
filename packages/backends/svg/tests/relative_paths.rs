//! Relative SVG coordinates round at each addition. Compare equivalent authorings after export.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;

use std::fmt::Write;

use border_support::{Case, PAD, Shot, alpha_deltas};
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

fn circle(degrees: f64, direction: f64, diameter: f64) -> String {
    // Author the circle in hundredths. Its four displacements sum to exactly zero.
    let at = |i: usize, t: f64| {
        let (s, c) = (degrees.to_radians() + direction * i as f64 * std::f64::consts::FRAC_PI_2).sin_cos();
        let coord = |v: f64| (diameter * 50. * (1. + v)).round() / 100.;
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
            let path = circle(6.1 * f64::from(i) + 1.3, dir, 160.);
            let [relative, reference] = close_circle(&path).expect("four cubic arcs");
            if relative != reference {
                gaps += 4;
            }
            compare(&relative, &reference, &mut errors, &path);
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

const BOW: &str = "m7.05 3.74l43.1 43.4l43.1 43.4v-86.8l-43.1 43.4l-43.1 43.4z";
const STRAIGHT: &str = "M7.05 3.74L50.15 47.14L93.25 90.54V3.74L50.15 47.14L7.05 90.54Z";
const CIRCLE: &str = "m423.45 26.58c151.01 68.18 218.15 245.87 149.97 396.87\
    c-68.18 151.01 -245.87 218.15 -396.87 149.97c-151.01 -68.18 -218.15 -245.87 -149.97 -396.87\
    c68.18 -151.01 245.87 -218.15 396.87 -149.97z";
const BOTTOM: [f32; 4] = [1., 1., 24., 1.];

fn at_x(size: f32, x: f32, shape: BoxShape, widths: [f32; 4]) -> Case {
    Case { scroll: (x - PAD as f32, 0.), ..Case::shape(size, size, shape, widths) }
}

fn lobes() -> [[Shot; 2]; 3] {
    [
        ("m5.92 5.8h42.62v48.8h42.62v48.8h-42.62v-48.8h-42.62v-48.8z",
         "M5.92 5.8H48.54V54.6H91.16V103.4H48.54V54.6H5.92V5.8Z", [0., 0., 24., 0.]),
        (BOW, STRAIGHT, [0., 10., 0., 0.]),
        (BOW, STRAIGHT, BOTTOM),
    ].map(|(relative, absolute, widths)| {
        [relative, absolute].map(|d| at_x(160., 10., BoxShape::from_svg_path(d), widths).shoot())
    })
}

fn close_circle(path: &str) -> Option<[BoxShape; 2]> {
    let shape = BoxShape::from_svg_path(path);
    let BoxShape::Path(p) = &shape else { return None };
    let mut cmds = p.cmds.to_vec();
    let [ShapeCmd::MoveTo(sx, sy), _, _, _, ShapeCmd::CubicTo { x, y, .. }, ShapeCmd::Close] =
        cmds.as_mut_slice() else { return None };
    (*x, *y) = (*sx, *sy);
    let reference = BoxShape::path_with_rule(cmds, p.fill_rule);
    Some([shape, reference])
}

fn distant_circle() -> [Shot; 2] {
    close_circle(CIRCLE).expect("four cubic arcs").map(|shape| at_x(600., 1100., shape, BOTTOM).shoot())
}

/// Removing the opposite bank must leave the entire facing component unchanged.
/// Stop just above the U's concave corners, which connect its arms to the base.
fn banks() -> [[Shot; 2]; 3] {
    [
        ("M0 0H160V70H0Z M0 76H160V160H0Z", "M0 76H160V160H0Z", BOTTOM),
        ("M0 0H160L0 160H160Z", "M80 80L0 160H160Z", BOTTOM),
        ("M0 0H70V120H76V0H160V160H0Z", "M76 0H160V160H76Z", [1., 24., 1., 1.]),
    ].map(|(path, bank, widths)| {
        [path, bank].map(|d| at_x(160., 10., BoxShape::from_svg_path(d), widths).shoot())
    })
}

fn check_pairs(pairs: &[[Shot; 2]]) {
    let errors: Vec<_> = pairs.iter().map(|[a, b]| {
        assert!(b.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        alpha_deltas(a, b).filter(|&d| d > 60).count()
    }).collect();
    eprintln!("Changed pixels per pair {errors:?}");
    assert!(errors.iter().all(|&n| n <= 8), "changed pixels per pair {errors:?}");
}

fn check_banks(pairs: &[[Shot; 2]]) {
    let errors: Vec<_> = pairs.iter().zip([(0..160, 76..160), (0..160, 80..160), (76..160, 0..119)])
        .map(|([both, isolated], (cols, rows))| {
            assert_eq!(isolated.alpha(if cols.start == 0 { 80 } else { 159 }, rows.end - 1), 255);
            rows.flat_map(|y| cols.clone().map(move |x| (x, y)))
                .filter(|&(x, y)| both.alpha(x, y).abs_diff(isolated.alpha(x, y)) > 8)
                .count()
        }).collect();
    eprintln!("Changed pixels in bars, hourglass, U {errors:?}");
    assert_eq!(errors, [0; 3], "changed pixels in bars, hourglass, U");
}

#[test]
fn relative_vertex_revisits_reclassify_both_lobes() {
    check_pairs(&lobes());
}

#[test]
fn relative_circle_closes_across_a_layout_ulp() {
    check_pairs(&[distant_circle()]);
}

#[test]
fn mixed_pens_do_not_bleed_across_gaps() {
    check_banks(&banks());
}

#[test]
fn relative_circles_have_the_same_pen_as_an_exact_closure_at_every_origin() {
    // Compare every pen command before rasterization. The original control
    // hull that sizes the mask may still differ at a rounded coordinate.
    fn pen(s: &str) -> &str {
        let mask = s.split_once("<mask ").expect("mask").1;
        mask.split_once('>').expect("bounds").1.split_once("</mask>").expect("pen").0
    }

    let origins = [10., 1100., 1500., 2100., 3000., 10_000., 20_000.];
    let mut failures = [0; 7];
    for i in 0..60 {
        for dir in [1., -1.] {
            let path = circle(6.1 * f64::from(i) + 1.3, dir, 600.);
            let shapes = close_circle(&path).expect("four cubic arcs");
            for (j, x) in origins.into_iter().enumerate() {
                let [a, b] = shapes.each_ref().map(|shape| {
                    let (mut backend, store) = at_x(600., x, shape.clone(), BOTTOM).prepare(1.);
                    backend.export_svg(&store)
                });
                failures[j] += usize::from(pen(&a) != pen(&b));
            }
        }
    }
    assert_eq!(failures, [0; 7], "different circle pens by origin {origins:?}");
}

#[test]
#[ignore = "requires Node 22+ and Chrome or Chromium"]
fn chrome_inward_pen_pixels() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut pairs = Vec::from(lobes());
    pairs.push(distant_circle());
    pairs.extend(banks());
    let mut chrome = Command::new("node")
        .arg("tests/border_support/chrome.mjs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start Chrome test");
    let mut input = chrome.stdin.take().expect("SVG input");
    for (i, shot) in pairs.iter().flatten().enumerate() {
        if i > 0 {
            input.write_all(&[0]).expect("delimiter");
        }
        input.write_all(shot.svg.as_bytes()).expect("SVG");
    }
    drop(input);
    let output = chrome.wait_with_output().expect("Chrome pixels");
    assert!(output.status.success());
    let mut alpha = output.stdout.into_iter();
    for shot in pairs.iter_mut().flatten() {
        for pixel in shot.rgba.as_chunks_mut::<4>().0 {
            pixel[3] = alpha.next().expect("missing Chrome pixel");
        }
    }
    assert!(alpha.next().is_none());
    check_pairs(&pairs[..4]);
    check_banks(&pairs[4..]);
}
