//! Per-side borders of polygons and paths, measured after rasterization by the width each edge has
//! to show.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;

use border_support::{Case, DISTINCT, WHITE, contour, difference, l_shape, path};
use nativeview_tables::shape::{BoxShape, DimCoord, PolyVertex, ShapeFillRule};

fn square(x: f32, y: f32, size: f32) -> [(DimCoord, DimCoord); 4] {
    [(x, y), (x + size, y), (x + size, y + size), (x, y + size)].map(|(x, y)| (DimCoord::px(x), DimCoord::px(y)))
}

/// `l_shape` drawn counterclockwise, and as a sharp polygon.
fn l_shapes() -> [BoxShape; 3] {
    let at = |x: f32, y: f32| (DimCoord::px(x), DimCoord::px(y));
    let back = [at(0., 0.), at(0., 100.), at(100., 100.), at(100., 50.), at(50., 50.), at(50., 0.)];
    let mut ahead = back;
    ahead.reverse();
    [l_shape(), path(&back, ShapeFillRule::NonZero), BoxShape::polygon(ahead)]
}

#[test]
fn concave_edges_are_as_thick_as_the_side_they_face() {
    for shape in l_shapes() {
        for widths in [[4., 4., 3., 4.], [5., 2., 3., 1.], [6., 6., 2., 2.], [4., 0., 0., 0.], [0., 6., 0., 0.], [0., 0., 0., 3.]] {
            for colors in [WHITE, DISTINCT] {
                let shot = Case::shape(100., 100., shape.clone(), widths).colors(colors).shoot();
                let [wt, wr, wb, wl] = widths;
                for y in 0..100 {
                    for x in 0..100 {
                        let (cx, cy) = (x as f32, y as f32);
                        if x >= 50 && y < 50 {
                            assert_eq!(shot.alpha(x, y), 0, "outside ({x},{y}) {widths:?}\n{}", shot.svg);
                            continue;
                        }
                        // The joint of the two concave edges is round, but has no gap.
                        if cx >= 50. - wr && x < 50 && y >= 50 && cy < 50. + wt {
                            let (u, v) = ((50. - cx) / wr, (cy + 1. - 50.) / wt);
                            let got = shot.alpha(x, y);
                            assert!(u * u + v * v > 1. || got >= 180, "joint ({x},{y}) {widths:?}: {got}\n{}", shot.svg);
                            continue;
                        }
                        let ring = cx < wl
                            || cy >= 100. - wb
                            || if x < 50 { cy < wt || (y < 50 && cx >= 50. - wr) } else { cy < 50. + wt || cx >= 100. - wr };
                        let got = shot.alpha(x, y);
                        let ok = if ring { got >= if colors == WHITE { 250 } else { 180 } } else { got <= 5 };
                        assert!(ok, "({x},{y}) {widths:?} ring={ring} got {got}\n{}", shot.svg);
                    }
                }
            }
        }
    }
}

#[test]
fn borders_far_down_a_page_look_like_those_at_its_top() {
    for shape in [l_shape(), BoxShape::regular_polygon(6, 10.), BoxShape::ellipse(50., 50., 50., 50.)] {
        for widths in [[0., 0., 0., 3.], [4., 0., 2., 1.]] {
            let top = Case::shape(100., 100., shape.clone(), widths);
            let far = Case { down: 40_000., ..Case::shape(100., 100., shape.clone(), widths) }.shoot();
            let off = difference(&top.shoot(), &far);
            assert!(off <= 72, "{shape:?} {widths:?}: {off}\n{}", far.svg);
        }
    }
}

#[test]
fn slanted_edges_blend_the_two_sides_they_face() {
    let at = |x: f32, y: f32| PolyVertex::new(DimCoord::px(x), DimCoord::px(y));
    let diamond = BoxShape::polygon([at(50., 0.), at(100., 50.), at(50., 100.), at(0., 50.)]);
    let shot = Case::shape(100., 100., diamond, [4., 2., 1., 4.]).shoot();
    // Column ink is the thickness across the edge times sqrt(2); half of each square counts.
    let blend = |a: f32, b: f32| ((a * a + b * b) / 2.).sqrt() * 2f32.sqrt();
    for (x, rows, want) in [
        (25, 0..50, blend(4., 4.)),
        (25, 50..100, blend(4., 1.)),
        (74, 0..50, blend(2., 4.)),
        (74, 50..100, blend(2., 1.)),
    ] {
        let ink = shot.column(x, rows.clone());
        assert!((ink - want).abs() < 0.2, "x={x} {rows:?}: {ink} instead of {want}\n{}", shot.svg);
    }
}

#[test]
fn overlapping_nonzero_subpaths_stay_hollow() {
    let cmds: Vec<_> = [square(0., 0., 60.), square(40., 40., 60.)].iter().flat_map(|s| contour(s)).collect();
    let shape = BoxShape::path_with_rule(cmds, ShapeFillRule::NonZero);
    for colors in [WHITE, DISTINCT] {
        let shot = Case::shape(100., 100., shape.clone(), [4., 4., 3., 4.]).colors(colors).shoot();
        for (x, y) in [(50, 50), (49, 51), (20, 20), (80, 80)] {
            assert_eq!(shot.alpha(x, y), 0, "interior ({x},{y})\n{}", shot.svg);
        }
        for (x, y) in [(30, 2), (2, 30), (58, 20), (80, 42), (98, 80), (80, 98), (42, 80), (20, 58)] {
            assert_eq!(shot.alpha(x, y), 255, "edge ({x},{y})\n{}", shot.svg);
        }
        assert_eq!(shot.alpha(80, 20), 0);
    }
}

#[test]
fn the_rim_of_a_hole_carries_the_side_it_faces() {
    // Both rings run clockwise: only the fill rule says that the inner square is a hole.
    let cmds: Vec<_> = [square(0., 0., 100.), square(30., 30., 40.)].iter().flat_map(|s| contour(s)).collect();
    let shot = Case::shape(100., 100., BoxShape::path(cmds), [6., 0., 2., 0.]).shoot();
    // The upper rim faces down (bottom, 2px above the hole), the lower rim up (top, 6px below it).
    for (y, want) in [(29, 255), (28, 255), (27, 0), (70, 255), (75, 255), (76, 0), (50, 0)] {
        assert_eq!(shot.alpha(50, y), want, "y={y}\n{}", shot.svg);
    }
    for x in [28, 29, 70, 71] {
        assert_eq!(shot.alpha(x, 50), 0, "x={x}\n{}", shot.svg);
    }
}
