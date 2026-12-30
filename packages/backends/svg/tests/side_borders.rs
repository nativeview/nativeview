//! Per-side borders measured after rasterization: every pixel of a corner-based contour against the
//! exact CSS ring. `free_form_borders.rs` covers polygons and paths.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;

use border_support::{Case, DISTINCT, PAD, Shot, WHITE, difference, l_shape};
use nativeview_store::Rgba;
use nativeview_tables::shape::{BoxShape, CornerSpec, DimCoord};
use nativeview_tables::tables::{BorderStyle, CornerCurve};
use parity_support::rasterize_skia_rgba;

/// A rounded box with elliptical corners `[TL, TR, BR, BL]`.
#[derive(Clone, Copy)]
struct Rounded {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
    radii: [(f32, f32); 4],
}

impl Rounded {
    /// The radii after CSS Backgrounds 3 §5.5 shrinks corners that overlap.
    fn fitted(mut self) -> Self {
        let (w, h, e) = (self.r - self.l, self.b - self.t, self.radii);
        let sums =
            [(e[0].0 + e[1].0, w), (e[1].1 + e[2].1, h), (e[2].0 + e[3].0, w), (e[3].1 + e[0].1, h)];
        let f = sums.into_iter().fold(1f32, |f, (sum, len)| if sum > len { f.min(len / sum) } else { f });
        self.radii = e.map(|(x, y)| (x * f, y * f));
        self
    }

    fn inset(self, [wt, wr, wb, wl]: [f32; 4]) -> Option<Self> {
        let by = [(wl, wt), (wr, wt), (wr, wb), (wl, wb)];
        let mut radii = self.radii;
        for (r, w) in radii.iter_mut().zip(by) {
            *r = (r.0 - w.0, r.1 - w.1);
            if r.0 <= 0. || r.1 <= 0. {
                *r = (0., 0.);
            }
        }
        let inner = Self { l: self.l + wl, t: self.t + wt, r: self.r - wr, b: self.b - wb, radii };
        (inner.r > inner.l && inner.b > inner.t).then(|| inner.fitted())
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        if x < self.l || x > self.r || y < self.t || y > self.b {
            return false;
        }
        let from = [(x - self.l, y - self.t), (self.r - x, y - self.t), (self.r - x, self.b - y), (x - self.l, self.b - y)];
        self.radii.iter().zip(from).all(|(&(rx, ry), (u, v))| {
            u >= rx || v >= ry || ((rx - u) / rx).powi(2) + ((ry - v) / ry).powi(2) <= 1.
        })
    }
}

/// The exact coverage of the pixel at `(l, t)` by `outer` without `inner`, and whether it is
/// certain, because no edge crosses the pixel.
fn coverage(outer: &Rounded, inner: Option<&Rounded>, l: f32, t: f32) -> (f32, bool) {
    const STEPS: usize = 8;
    let in_inner = |x: f32, y: f32| inner.is_some_and(|i| i.contains(x, y));
    let (r, b) = (l + 1., t + 1.);
    // Around the box and in the content box, which is convex, there is nothing to sample.
    if r <= outer.l || l >= outer.r || b <= outer.t || t >= outer.b
        || (in_inner(l, t) && in_inner(r, t) && in_inner(l, b) && in_inner(r, b))
    {
        return (0., true);
    }
    let beside = inner.is_none_or(|i| r <= i.l || l >= i.r || b <= i.t || t >= i.b);
    if beside && [(l, t), (r, t), (l, b), (r, b)].into_iter().all(|(x, y)| outer.contains(x, y)) {
        return (1., true);
    }
    let (mut inside, mut ring) = (0, 0);
    for s in 0..STEPS * STEPS {
        let x = l + ((s % STEPS) as f32 + 0.5) / STEPS as f32;
        let y = t + ((s / STEPS) as f32 + 0.5) / STEPS as f32;
        if outer.contains(x, y) {
            inside += 1;
            ring += u32::from(!in_inner(x, y));
        }
    }
    (ring as f32 / (STEPS * STEPS) as f32, inside == 0 && !touches(outer, l, t))
}

/// Compares every pixel with the exact coverage of `outer` minus `outer` inset by the widths, for
/// sides of one color and of four.
fn assert_ring(name: &str, mut case: Case, outer: Rounded) {
    let outer = outer.fitted();
    let inner = outer.inset(case.widths);
    let pad = PAD as i32;
    let (right, bottom) = (case.size.0.ceil() as i32 + pad, case.size.1.ceil() as i32 + pad);
    let pixels: Vec<_> = (-pad..bottom)
        .flat_map(|y| (-pad..right).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, coverage(&outer, inner.as_ref(), x as f32 - case.shift, y as f32 - case.shift)))
        .collect();
    for (colors, lost, share) in [(WHITE, 0.27, 0.03), (DISTINCT, 0.35, 0.06)] {
        case.colors = colors;
        let shot = case.shoot();
        let (mut total, mut wrong) = (0f32, 0f32);
        for &(x, y, (want, certain)) in &pixels {
            let got = f32::from(shot.alpha(x, y)) / 255.;
            // The rasterizer looks at four lines per pixel, so one flat edge is off by up to 1/4.
            // Two colors meet in antialiased edges along a miter, which cover up to 1/4 less.
            let more = if certain { 0.02 } else { 0.27 };
            assert!(
                got - want <= more && want - got <= lost,
                "{name} {:?} at ({x},{y}): want {want:.2}, got {got:.2}\n{}",
                case.widths,
                shot.svg
            );
            total += want;
            wrong += got - want;
        }
        // Rounding evens out over the ring, a wrong thickness adds up.
        assert!(wrong.abs() <= total * share + 1.5, "{name} {:?}: {wrong:.1} of {total:.1}\n{}", case.widths, shot.svg);
    }
}

/// Whether `outer` comes within a rounding error of the pixel at `(x, y)`.
fn touches(outer: &Rounded, x: f32, y: f32) -> bool {
    (0..=8).any(|i| {
        let d = i as f32 * 0.15 - 0.1;
        [(d, -0.1), (d, 1.1), (-0.1, d), (1.1, d)].into_iter().any(|(u, v)| outer.contains(x + u, y + v))
    })
}

const WIDTHS: [[f32; 4]; 9] = [
    [4., 4., 1., 4.],
    [1., 1., 4., 1.],
    [16., 16., 1., 16.],
    [6., 0., 0., 0.],
    [0., 0., 3., 0.],
    [0., 5., 0., 0.],
    [3., 0., 3., 0.],
    [2., 7., 0., 4.],
    [8., 1., 2., 3.],
];

#[test]
fn elongated_ellipse_shows_its_thin_bottom_border_without_gaps() {
    let shape = BoxShape::ellipse(100., 20., 100., 20.);
    let case = Case::shape(200., 40., shape, [4., 4., 1., 4.]);
    for case in [case, Case::shape(200., 40., BoxShape::ellipse(100., 20., 100., 20.), [4., 4., 1., 4.]).colors(DISTINCT)] {
        let shot = case.shoot();
        for x in 0..200 {
            let ink = shot.column(x, 20..40);
            assert!(ink > 0.7, "bottom border interrupted at x={x}: {ink}\n{}", shot.svg);
        }
        for x in [22, 26, 30, 177, 173, 169] {
            let edge = 20. + 20. * (1. - ((x as f32 + 0.5 - 100.) / 100.).powi(2)).sqrt();
            assert!(shot.column(x, (edge - 3.) as i32..40) > 0.9, "gap at x={x}\n{}", shot.svg);
        }
    }
}

fn ellipses(w: f32, h: f32) {
    let outer = Rounded { l: 0., t: 0., r: w, b: h, radii: [(w / 2., h / 2.); 4] };
    for widths in WIDTHS {
        let shape = BoxShape::ellipse(w / 2., h / 2., w / 2., h / 2.);
        assert_ring("ellipse", Case::shape(w, h, shape, widths), outer);
    }
}

fn corner_shapes(w: f32, h: f32) {
    let px = |r: f32| CornerSpec::round(r);
    let min = w.min(h);
    let full = |radii: [f32; 4]| Rounded { l: 0., t: 0., r: w, b: h, radii: radii.map(|r| (r, r)) };
    let shapes = [
        ("rounded_top 12", BoxShape::corners(px(12.), px(12.), px(0.), px(0.)), full([12., 12., 0., 0.])),
        ("rounded_top 16", BoxShape::corners(px(16.), px(16.), px(0.), px(0.)), full([16., 16., 0., 0.])),
        ("mixed", BoxShape::corners(px(20.), px(0.), px(8.), px(30.)), full([20., 0., 8., 30.])),
        ("percent", BoxShape::rect(DimCoord::pct(25.)), full([min * 0.25; 4])),
        ("oversized", BoxShape::rect(500.), full([500.; 4])),
        ("sharp", BoxShape::rect(0.), full([0.; 4])),
        ("capsule", BoxShape::capsule(), full([min / 2.; 4])),
        (
            "inset",
            BoxShape::inset(2., 3., 4., 5., 9.),
            Rounded { l: 5., t: 2., r: w - 3., b: h - 4., radii: [(9., 9.); 4] },
        ),
    ];
    for (name, shape, outer) in shapes {
        for widths in WIDTHS {
            assert_ring(name, Case::shape(w, h, shape.clone(), widths), outer);
        }
    }
}

/// `border-radius` without a shape.
fn rounded_boxes(w: f32, h: f32) {
    for radius in [0., 3., 12., 500.] {
        let r = f32::min(radius, w.min(h) / 2.);
        let outer = Rounded { l: 0., t: 0., r: w, b: h, radii: [(r, r); 4] };
        for widths in WIDTHS {
            assert_ring(&format!("radius {radius}"), Case::rounded(w, h, radius, widths), outer);
        }
    }
}

macro_rules! at_every_aspect {
    ($($size:ident: $w:expr, $h:expr;)*) => {$(
        mod $size {
            #[test]
            fn ellipses_carry_the_exact_ring() { super::ellipses($w, $h); }
            #[test]
            fn corner_shapes_inset_each_corner_by_its_own_two_sides() { super::corner_shapes($w, $h); }
            #[test]
            fn rounded_boxes_carry_the_same_ring_as_their_shape() { super::rounded_boxes($w, $h); }
        }
    )*};
}

at_every_aspect! {
    wide: 200., 40.;
    tall: 40., 200.;
    square: 120., 120.;
    odd: 61., 37.;
    large: 300., 80.;
}

#[test]
fn a_circle_beside_its_box_carries_the_exact_ring() {
    for widths in WIDTHS {
        let case = Case::shape(120., 80., BoxShape::circle(70., 30., 20.), widths);
        assert_ring("circle", case, Rounded { l: 50., t: 10., r: 90., b: 50., radii: [(20., 20.); 4] });
    }
}

#[test]
fn a_side_wider_than_the_opposite_corner_never_paints_past_the_outer_edge() {
    let outer = Rounded { l: 0., t: 0., r: 100., b: 100., radii: [(50., 50.); 4] };
    for widths in [[4., 60., 4., 4.], [70., 4., 4., 4.], [4., 4., 80., 30.], [60., 30., 40., 1.]] {
        assert_ring("circle box", Case::rounded(100., 100., 50., widths), outer);
        assert_ring("circle", Case::shape(100., 100., BoxShape::circle(50., 50., 50.), widths), outer);
    }
}

#[test]
fn borders_between_pixels_keep_the_coverage_of_a_single_edge() {
    let outer = Rounded { l: 0., t: 0., r: 100., b: 60., radii: [(12., 12.); 4] };
    for widths in [[4., 4., 1., 4.], [3., 0., 3., 0.]] {
        assert_ring("half pixel", Case { shift: 0.5, ..Case::rounded(100., 60., 12., widths) }, outer);
    }
}

#[test]
fn sides_keep_their_own_color_up_to_the_miter() {
    for (radius, shape) in [(0., None), (12., None), (0., Some(BoxShape::ellipse(60., 40., 60., 40.)))] {
        let case = Case { shape, ..Case::rounded(120., 80., radius, [6., 5., 4., 3.]).colors(DISTINCT) };
        let shot = case.shoot();
        for (i, (x, y)) in [(60, 2), (117, 40), (60, 78), (1, 40)].into_iter().enumerate() {
            let want = [DISTINCT[i].r(), DISTINCT[i].g(), DISTINCT[i].b(), 255];
            assert_eq!(shot.at(x, y), want, "side {i} radius {radius}\n{}", shot.svg);
        }
    }
}

#[test]
fn a_wide_side_keeps_out_of_the_opposite_corners() {
    let [top, right, bottom, left] = DISTINCT;
    let pill = Case::rounded(160., 80., 40., [1., 1., 1., 20.]).colors(DISTINCT);
    let shape = Case::shape(160., 80., BoxShape::regular_polygon(6, 4.), [2., 2., 2., 30.]).colors(DISTINCT);
    for (name, shot) in [("pill", pill.shoot()), ("hexagon", shape.shoot())] {
        let paints = |x: i32, y: i32, side: Rgba| {
            let [r, g, b, a] = shot.at(x, y);
            a > 0 && (r > 200) == (side.r() > 0) && (g > 200) == (side.g() > 0) && (b > 200) == (side.b() > 0)
        };
        for x in 90..160 {
            for y in 0..80 {
                assert!(!paints(x, y, left), "{name}: left side at ({x},{y})\n{}", shot.svg);
            }
        }
        let count = |side: Rgba| (90..160).flat_map(|x| (0..80).map(move |y| (x, y))).filter(|&(x, y)| paints(x, y, side)).count();
        for side in [top, right, bottom] {
            assert!(count(side) > 10, "{name}: {side:?} is missing\n{}", shot.svg);
        }
    }
}

#[test]
fn sides_of_one_color_meet_without_a_seam() {
    for widths in [[1., 1., 4., 1.], [3., 1., 2., 5.], [2., 2., 0., 0.]] {
        let shot = Case::rounded(80., 40., 0., widths).shoot();
        for y in 0..40 {
            for x in 0..80 {
                let (cx, cy) = (x as f32, y as f32);
                let ring = cy < widths[0] || cx >= 80. - widths[1] || cy >= 40. - widths[2] || cx < widths[3];
                assert_eq!(shot.alpha(x, y), if ring { 255 } else { 0 }, "({x},{y}) {widths:?}\n{}", shot.svg);
            }
        }
        assert_eq!(shot.svg.matches("<path").count(), 1, "{}", shot.svg);
    }
    // Rounded: the bottom corners are crossed by the miter of a 4px and a 1px side.
    for curve in [CornerCurve::Circular, CornerCurve::Continuous] {
        let shot = Case { curve, ..Case::rounded(80., 80., 16., [1., 1., 4., 1.]) }.shoot();
        for i in 0..14 {
            assert_eq!(shot.alpha(20 + i, 77), 255, "{curve:?}\n{}", shot.svg);
        }
        assert_eq!(shot.svg.matches("<path").count(), 1, "{}", shot.svg);
    }
    // Translucent sides are blended once.
    let half = [Rgba::new(255, 255, 255, 128); 4];
    for shape in [None, Some(BoxShape::rect(12.)), Some(l_shape())] {
        let shot = Case { shape, ..Case::rounded(100., 100., 0., [6., 6., 3., 6.]).colors(half) }.shoot();
        let darkest = shot.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap();
        assert!((127..=129).contains(&darkest), "{darkest}\n{}", shot.svg);
    }
}

#[test]
fn a_side_of_another_color_leaves_the_rest_joined() {
    let mut colors = WHITE;
    colors[0] = Rgba::rgb(255, 0, 0);
    let shot = Case::rounded(60., 60., 0., [2., 1., 4., 1.]).colors(colors).shoot();
    for (x, y) in [(0, 56), (0, 58), (0, 59), (59, 57), (59, 59)] {
        assert_eq!(shot.at(x, y), [255; 4], "({x},{y})\n{}", shot.svg);
    }
    assert_eq!(shot.at(30, 1), [255, 0, 0, 255]);
}

#[test]
fn corner_shapes_match_skia() {
    let px = |r: f32| CornerSpec::round(r);
    for (radius, widths) in [(12., [4., 4., 1., 4.]), (16., [16., 16., 1., 16.]), (20., [2., 6., 4., 3.])] {
        let shape = BoxShape::corners(px(radius), px(radius), px(0.), px(0.));
        for case in [Case::shape(120., 90., shape, widths), Case::rounded(120., 90., radius, widths)] {
            let (w, h) = case.pixels();
            let (store, changes) = case.build();
            let skia = rasterize_skia_rgba(&store, &changes, w as u32, h as u32, nativeview_abi::ColorRgba::BLACK);
            let shot = case.shoot();
            let far = (shot.rgba.as_chunks::<4>().0.iter().zip(skia.as_chunks::<4>().0))
                .filter(|(svg, skia)| svg[3].abs_diff(skia[0]) > 72)
                .count();
            // Skia clips each side on its own, which leaves its seams along the miters.
            assert!(far <= 4, "radius {radius} {widths:?}: {far} pixels\n{}", shot.svg);
        }
    }
}

#[test]
fn a_ring_of_almost_equal_sides_looks_like_the_uniform_border() {
    // Continuous corners used to be about 14% too thick here.
    for (radius, width) in [(20., 4.), (32., 6.), (12., 1.), (6., 8.)] {
        let ring = |last: f32| {
            Case { curve: CornerCurve::Continuous, ..Case::rounded(120., 120., radius, [width, width, width, last]) }.shoot()
        };
        let off = difference(&ring(width), &ring(width + 0.002));
        assert!(off <= 24, "radius {radius} width {width}: {off}\n{}", ring(width + 0.002).svg);
    }
    let corners = [
        CornerSpec::squircle(24.),
        CornerSpec::smooth(24., 0.5),
        CornerSpec::smooth(24., 0.004),
        CornerSpec::bevel(24.),
        CornerSpec::scoop(24.),
        CornerSpec::notch(24.),
        CornerSpec::superellipse(24., 2.),
        CornerSpec::superellipse(24., -2.),
    ];
    let hexagon = BoxShape::regular_polygon(6, 10.);
    let shapes = corners.into_iter().map(|c| BoxShape::corners(c, c, c, c)).chain([hexagon, l_shape()]);
    let off: Vec<_> = shapes
        .map(|shape| {
            let ring = |last: f32| Case::shape(100., 100., shape.clone(), [4., 4., 4., last]).shoot();
            let (uniform, sides) = (ring(4.), ring(4.002));
            let ink = |shot: &Shot| (0..100).map(|x| shot.column(x, 0..100)).sum::<f32>();
            (difference(&uniform, &sides), ink(&sides) / ink(&uniform), format!("{shape:?}"))
        })
        .collect();
    // Single pixels differ where two pens meet and where the uniform border follows a continuous
    // corner at a constant distance; the thickness must not.
    assert!(off.iter().all(|(off, ink, _)| *off <= 90 && (ink - 1.).abs() < 0.015), "{off:#?}");
}

#[test]
fn styled_sides_stay_inside_their_own_side() {
    let shapes = [None, Some(BoxShape::rect(14.)), Some(BoxShape::circle(50., 50., 50.)), Some(l_shape())];
    for style in [BorderStyle::Dashed, BorderStyle::Dotted, BorderStyle::Double] {
        for shape in &shapes {
            let case = Case { shape: shape.clone(), style, ..Case::rounded(100., 100., 0., [6., 0., 0., 0.]) };
            let shot = case.shoot();
            let ink: f32 = (0..100).map(|x| shot.column(x, 0..7)).sum();
            assert!(ink > 40., "{style:?} {shape:?}: {ink}\n{}", shot.svg);
            for y in 60..100 {
                for x in 0..100 {
                    assert!(shot.alpha(x, y) <= 5, "{style:?} {shape:?} ({x},{y})\n{}", shot.svg);
                }
            }
        }
    }
}

#[test]
fn borders_that_cover_the_whole_box_fill_it() {
    for shape in [None, Some(BoxShape::rect(8.)), Some(BoxShape::capsule()), Some(l_shape())] {
        for colors in [WHITE, DISTINCT] {
            let case = Case { shape: shape.clone(), ..Case::rounded(100., 100., 0., [60., 50., 70., 55.]).colors(colors) };
            let shot = case.shoot();
            for (x, y) in [(25, 25), (25, 75), (75, 75), (20, 60)] {
                assert!(shot.alpha(x, y) >= 185, "({x},{y}) {shape:?}\n{}", shot.svg);
            }
        }
    }
}

#[test]
fn square_corners_preserve_the_fitted_ring_at_fractional_origins() {
    let [a, b, c, d] = [0., 21., 0., 21.].map(CornerSpec::round);
    for colors in [WHITE, DISTINCT] {
        let ring = |x: f32, y: f32| {
            let shape = BoxShape::corners(a, b, c, d);
            let case = Case {
                origin: (x, y),
                ..Case::shape(53., 21., shape, [9., 3., 2., 4.]).colors(colors)
            };
            let (mut backend, store) = case.prepare(3.);
            let svg = backend.export_svg(&store);
            // Compare at device resolution, aligning the two origins to the same pixel.
            let transform = tiny_skia::Transform::from_row(3., 0., 0., 3., -3. * x, -3. * y);
            let rgba = parity_support::rasterize_svg_transformed(&svg, 159, 63, transform);
            Shot { svg, w: 159, rgba }
        };
        // The two positions have identical phases on the device grid. At the second
        // origin (y + 21) - 21 rounds below y, changing the control-point hull by one ULP.
        let (a, b) = (ring(31. / 3., 26. / 3.), ring(7. / 3., 8. / 3.));
        let off = difference(&a, &b);
        assert!(off <= 1, "coverage changed by {off}\n{}\n{}", a.svg, b.svg);
    }
}

#[test]
fn a_zero_width_neighbor_leaves_one_antialiased_edge() {
    for widths in [[4., 0., 4., 0.], [0., 4., 0., 4.]] {
        let case = Case { shift: 0.5, ..Case::shape(40., 40., BoxShape::rect(0.), widths).colors(DISTINCT) };
        let shot = case.shoot();
        for end in [0, 40] {
            for along in [1, 2, 3, 37, 38, 39] {
                let (x, y) = if widths[0] > 0. { (end, along) } else { (along, end) };
                // The scan converter rounds a horizontal half-pixel down by one alpha unit.
                if widths[0] > 0. {
                    assert_eq!(shot.alpha(x, y), 128, "({x},{y})\n{}", shot.svg);
                } else {
                    assert!(shot.alpha(x, y).abs_diff(128) <= 1, "({x},{y})\n{}", shot.svg);
                }
            }
        }
    }
}
