//! Per-side borders of polygons and paths, measured after rasterization by the width each edge has
//! to show.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;

use border_support::{Case, DISTINCT, WHITE, circle_path, contour, difference, l_shape, path};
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
                let shot = Case::shape(100., 100., shape.clone(), widths).colors(colors).follow_curve().shoot();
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
            let far = Case { scroll: (0., 40_000.), ..Case::shape(100., 100., shape.clone(), widths) }.shoot();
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
    let shot = Case::shape(100., 100., BoxShape::path(cmds), [6., 0., 2., 0.]).follow_curve().shoot();
    // The upper rim faces down (bottom, 2px above the hole), the lower rim up (top, 6px below it).
    for (y, want) in [(29, 255), (28, 255), (27, 0), (70, 255), (75, 255), (76, 0), (50, 0)] {
        assert_eq!(shot.alpha(50, y), want, "y={y}\n{}", shot.svg);
    }
    for x in [28, 29, 70, 71] {
        assert_eq!(shot.alpha(x, 50), 0, "x={x}\n{}", shot.svg);
    }
}

#[test]
fn a_single_bottom_pen_follows_curves_instead_of_their_chords() {
    use nativeview_engine::shape::box_shape_contains_point;
    use nativeview_tables::shape::CornerSpec;

    let corners = |c| BoxShape::corners(c, c, c, c);
    let shapes = [
        ("circle", BoxShape::from_svg_path("M80 0C124 0 160 36 160 80S124 160 80 160S0 124 0 80S36 0 80 0Z")),
        ("blob", BoxShape::from_svg_path("M0 70C10 -10 150 0 160 60C160 160 10 200 0 70Z")),
        ("scoop", corners(CornerSpec::scoop(62.))),
        ("hexagon", BoxShape::regular_polygon(6, 32.)),
        ("superellipse", corners(CornerSpec::superellipse(75., 2.))),
    ];
    let mut failures = Vec::new();
    for (name, shape) in shapes {
        let shot = Case::shape(160., 160., shape.clone(), [0., 0., 5., 0.]).follow_curve().shoot();
        // On each vertical scanline the pen must reach five pixels up from the actual contour.
        let mut tested = 0;
        for x in 3..157 {
            let inside = |x: i32, y: i32| box_shape_contains_point(&shape, x as f32 + 0.5, y as f32 + 0.5, 160., 160.);
            let Some(y) = (8..160).rev().find(|&y| inside(x, y)) else { continue };
            if ![x - 1, x + 1].iter().all(|&u| inside(u, y - 2) && !inside(u, y + 3)) {
                continue;
            }
            tested += 1;
            let ink = shot.column(x, y - 7..y + 3);
            if !(4.35..=5.65).contains(&ink) || shot.alpha(x, y - 2) < 225 || shot.alpha(x, y - 6) > 30 {
                failures.push((name, x, y, ink));
            }
        }
        assert!(tested > 100, "{name} had only {tested} testable columns");
    }
    assert!(failures.is_empty(), "{} wrong columns: {failures:?}", failures.len());
}

nativeview_test_support::install_counting_allocator!();

#[test]
fn large_polygon_pens_reuse_storage_and_keep_their_facing() {
    let mut measurements = Vec::new();
    for (count, radius, clockwise) in [(65, 0., true), (129, 2., false), (1024, 0., false)] {
        let case = Case::polygon(count, radius, clockwise);
        let (mut backend, store) = case.prepare(1.);
        let mut svg = backend.export_svg(&store);
        let first = svg.clone();
        let start = std::time::Instant::now();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        measurements.push((count, stats.allocs, start.elapsed()));
        assert_eq!(first, svg);
        let (w, h) = case.pixels();
        let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
        let shot = border_support::Shot { svg, w, rgba };
        for (i, (x, y, dx, dy)) in [(80, 0, 0, 1), (159, 80, -1, 0), (80, 159, 0, -1), (0, 80, 1, 0)].into_iter().enumerate() {
            let ink = (0..12).map(|d| f32::from(shot.alpha(x + dx * d, y + dy * d)) / 255.).sum::<f32>();
            assert!((ink - case.widths[i]).abs() < 0.4, "{count} vertices, side {i}: {ink}");
        }
    }
    eprintln!("Warm polygon exports (vertices, allocations, duration): {measurements:?}");
    assert!(measurements.iter().all(|&(_, allocs, _)| allocs == 0), "{measurements:?}");
}

#[test]
fn a_large_polygon_fill_and_stroke_track_changes_to_shape_and_bounds() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, Rgba};
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{Layout, Visual};

    let case = Case::polygon(65, 0., true);
    let (mut backend, mut store) = case.prepare(1.);
    let node = store.children(NodeId::ROOT)[0];
    let mut svg = backend.export_svg(&store);
    let (w, h) = case.pixels();
    // Change size alone, change the vertices at fixed bounds, then return to the first shape.
    for (width, fraction) in [(160., 1.), (120., 1.), (120., 0.7), (160., 1.)] {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(node).width(Length::points(width));
        let mut shape = case.shape.clone().expect("polygon");
        if let BoxShape::RoundedPolygon(vertices) = &mut shape {
            for vertex in std::sync::Arc::make_mut(vertices) {
                vertex.x.pct *= fraction;
            }
        }
        let shape = BoxShapeRes(shape);
        tx.edit::<Visual>(node).background(Rgba::WHITE).border_shape(Some(&shape));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit");
        backend.export_svg_into(&store, &mut svg);
        let first = svg.clone();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        assert_eq!(stats.allocs, 0, "{stats:?}");
        assert_eq!(svg, first);
        let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
        let shot = border_support::Shot { svg: first, w, rgba };
        let right = (width * fraction) as i32;
        assert_eq!(shot.at(right - 10, 80), [255; 4]);
        assert_eq!(shot.at(right - 2, 80), [0, 255, 0, 255]);
        assert_eq!(shot.alpha(right + 1, 80), 0);
    }
}

#[test]
fn thin_and_uneven_pens_follow_large_arcs() {
    use nativeview_tables::shape::CornerSpec;
    let mut errors = Vec::new();
    let mut precise = Vec::new();
    for d in [400, 800] {
        let size = d as f32;
        let corner = CornerSpec::superellipse(size * 0.5, 2.);
        let shapes = [
            ("circle", circle_path(d), [0., 0., size / 400., 0.]),
            ("superellipse", BoxShape::corners(corner, corner, corner, corner), [1., 1., 12., 1.]),
        ];
        for (name, shape, widths) in shapes {
            let shot = Case::shape(size, size, shape, widths).follow_curve().shoot();
            // The central half of the lower arc is shallow enough that the 1px horizontal
            // radius of the 12px pen adds under 0.02px to its vertical footprint.
            let mut worst = (0., 0);
            for x in d / 4..3 * d / 4 {
                let error = shot.column(x, d / 2..d) - widths[2];
                if error.abs() > f32::abs(worst.0) { worst = (error, x); }
            }
            errors.push((name, d, worst));
            // Four samples per pixel distinguish subpixel geometry from native coverage rounding.
            let (w, h) = (2 * d as usize, d as usize / 2);
            let pad = border_support::PAD as f32;
            let transform = tiny_skia::Transform::from_row(
                4., 0., 0., 4., -4. * pad - size, -4. * (pad + size) + h as f32,
            );
            let rgba = parity_support::rasterize_svg_transformed(&shot.svg, w as u32, h as u32, transform);
            let mut max_error = 0f32;
            for x in 0..w {
                let ink = (0..h).map(|y| u32::from(rgba[(y * w + x) * 4 + 3])).sum::<u32>();
                max_error = max_error.max((ink as f32 / (4. * 255.) - widths[2]).abs());
            }
            precise.push((name, d, max_error));
        }
    }
    eprintln!("Worst column errors {errors:?} at 4x {precise:?}");
    assert!(precise.iter().all(|(_, _, e)| *e <= 0.15), "{precise:?}");
    assert!(errors.iter().all(|(_, _, (e, _))| e.abs() <= 0.15), "{errors:?}");
}

#[test]
fn opposite_winding_lobes_face_opposite_sides() {
    let eight = BoxShape::from_svg_path("M0 0H100L50 50L0 100H100L50 50Z");
    let mut coverage = Vec::new();
    for widths in [[0., 0., 6., 0.], [6., 0., 0., 0.]] {
        let shot = Case::shape(100., 100., eight.clone(), widths).follow_curve().shoot();
        coverage.push((shot.column(50, 0..15), shot.column(50, 85..100)));
    }
    assert_eq!(coverage, [(0., 6.), (6., 0.)]);
}

#[test]
fn crossing_edges_do_not_reverse_the_left_wall() {
    let points = [(0., 0.), (100., 100.), (100., 0.), (0., 100.)];
    let bow = BoxShape::from_svg_path("M0 0L100 100V0L0 100Z");
    let polygon = BoxShape::polygon(points.map(|(x, y)| (DimCoord::px(x), DimCoord::px(y))));
    for shape in [bow, polygon] {
        let shot = Case::shape(100., 100., shape, [0., 10., 0., 0.]).follow_curve().shoot();
        for x in 0..100 {
            if (30..70).contains(&x) { continue; }
            assert_eq!(shot.alpha(x, 50), if x >= 90 { 255 } else { 0 }, "x={x}\n{}", shot.svg);
        }
    }
}

#[test]
fn a_hole_sharing_its_first_edge_with_the_box_keeps_its_top_rim() {
    let notch = BoxShape::from_svg_path("evenodd,M0 0H100V100H0Z M0 30V70H60V30Z");
    let shot = Case::shape(100., 100., notch, [0., 0., 8., 0.]).follow_curve().shoot();
    for y in 0..100 {
        let ink = (22..30).contains(&y) || y >= 92;
        assert_eq!(shot.alpha(30, y), if ink { 255 } else { 0 }, "y={y}\n{}", shot.svg);
    }
}

#[test]
fn one_rounded_vertex_cannot_widen_a_distant_concave_joint() {
    let vertices = [(0., 0.), (50., 0.), (50., 50.), (100., 50.), (100., 100.), (0., 100.)];
    let mut vertices = vertices.map(|(x, y)| PolyVertex::new(DimCoord::px(x), DimCoord::px(y)));
    vertices[0] = vertices[0].with_radius(12.);
    let shot = Case::shape(100., 100., BoxShape::polygon(vertices), [20., 0., 0., 0.]).follow_curve().shoot();
    for y in 50..70 {
        assert_eq!(shot.alpha(49, y), 0, "leak at y={y}\n{}", shot.svg);
        assert_eq!(shot.alpha(50, y), 255, "gap at y={y}");
    }
}

#[test]
fn a_cubic_with_coincident_endpoints_still_encloses_a_border() {
    let loop_path = BoxShape::from_svg_path("M80 0C230 160 -70 160 80 0Z");
    let shot = Case::shape(160., 160., loop_path, [1., 1., 6., 1.]).shoot();
    let ink = shot.column(80, 90..130);
    assert!((ink - 6.).abs() <= 0.15, "bottom ink {ink}");
}

#[test]
fn every_polygon_border_and_clip_reuses_its_warm_geometry() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, Rgba};
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{BorderStyle, Visual};

    let mut measurements = Vec::new();
    for count in [65, 1024] {
        for (style, widths) in [
            (BorderStyle::Solid, [4.; 4]),
            (BorderStyle::Dashed, [4.; 4]),
            (BorderStyle::Dashed, [2., 4., 6., 8.]),
            (BorderStyle::None, [0.; 4]),
        ] {
            let mut case = Case::polygon(count, 0., true).colors(WHITE);
            case.style = style;
            case.widths = widths;
            let (mut backend, mut store) = case.prepare(1.);
            let clip = style == BorderStyle::None;
            if clip {
                let shape = BoxShapeRes(case.shape.clone().expect("polygon"));
                let node = store.children(NodeId::ROOT)[0];
                let mut tx = store.tx();
                tx.edit::<Visual>(node).border_shape(None).clip_path(Some(&shape)).background(Rgba::WHITE);
                let mut changes = ChangeSet::default();
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("commit");
            }
            let mut svg = backend.export_svg(&store);
            let first = svg.clone();
            let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
            measurements.push((count, style, widths, stats.allocs));
            assert_eq!(first, svg);
            let (w, h) = case.pixels();
            let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
            let shot = border_support::Shot { svg, w, rgba };
            assert_eq!(shot.alpha(80, 80), if clip { 255 } else { 0 });
            assert_eq!(shot.alpha(2, 2), 0);
            assert!((60..100).any(|x| shot.alpha(x, 1) > 160), "{count} {style:?}");
        }
    }
    assert!(measurements.iter().all(|m| m.3 == 0), "{measurements:?}");
}

#[test]
fn a_large_concave_polygon_reuses_its_edge_classifications() {
    // A U has no point from which every edge is visible.
    let u = [(0., 0.), (40., 0.), (40., 100.), (120., 100.), (120., 0.), (160., 0.), (160., 160.), (0., 160.)];
    let shape = BoxShape::polygon((0..1024).map(|i| {
        let ((x, y), (a, b)) = (u[i / 128], u[(i / 128 + 1) % u.len()]);
        let t = (i % 128) as f32 / 128.;
        (DimCoord::px(x + t * (a - x)), DimCoord::px(y + t * (b - y)))
    }));
    let case = Case::shape(160., 160., shape, [5., 2., 3., 1.]);
    let (mut backend, store) = case.prepare(1.);
    let mut svg = backend.export_svg(&store);
    let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
    assert_eq!(stats.allocs, 0, "{stats:?}");
    let (w, h) = case.pixels();
    let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
    let shot = border_support::Shot { svg, w, rgba };
    assert_eq!(shot.column(80, 90..110), 5.);
    assert_eq!(shot.column(80, 150..160), 3.);
}

#[test]
fn warm_cubic_path_export_tracks_bounds_commands_and_widths_without_allocating() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, Rgba};
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{BorderStyle, BoxBorders, Layout, Visual};

    let shape = |r| border_support::cubic_ring(256, r);
    let case = Case::shape(160., 160., shape(0.5), [1., 2., 6., 4.]);
    let (mut backend, mut store) = case.prepare(1.);
    let node = store.children(NodeId::ROOT)[0];
    let mut svg = backend.export_svg(&store);
    let (w, h) = case.pixels();
    for (width, radius, bottom) in [(160., 0.5, 6.), (120., 0.5, 6.), (120., 0.4, 6.), (120., 0.4, 12.), (160., 0.5, 6.)] {
        let mut sides = BoxBorders::EMPTY;
        for (i, v) in [1., 2., bottom, 4.].into_iter().enumerate() {
            sides.set_side_width(i, v);
            sides.set_side_style(i, BorderStyle::Solid);
            sides.set_side_color(i, Rgba::WHITE);
        }
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(node).width(Length::points(width));
        tx.edit::<Visual>(node).border_shape(Some(&BoxShapeRes(shape(radius)))).box_borders(Some(&sides));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit");
        backend.export_svg_into(&store, &mut svg);
        let cold = svg.clone();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        assert_eq!(stats.allocs, 0, "{stats:?}");
        assert_eq!(svg, cold);
        let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
        let shot = border_support::Shot { svg: cold, w, rgba };
        let right = (width * (0.5 + radius)).round() as i32;
        let base = (160. * (0.5 + radius)).round() as i32;
        assert!(shot.alpha(right - 1, 80) > 225);
        assert!(shot.alpha(right, 80) < 30);
        assert!(shot.alpha(width as i32 / 2, base - 1) > 225);
        assert!((shot.column(width as i32 / 2, 80..160) - bottom).abs() < 0.2);
    }
}

#[test]
fn scaled_hairlines_stay_on_the_last_device_pixel() {
    use nativeview_tables::shape::CornerSpec;
    let c = CornerSpec::superellipse(20., 2.);
    let mut failures = Vec::new();
    for (dpr, width) in [(1.5, 1280), (2.75, 768), (2.75, 1280), (3., 390), (3., 1280)] {
        let w = 1. / dpr;
        let mut case = Case::shape(width as f32, 100., BoxShape::corners(c, c, c, c), [w, w, 4., w]);
        case.origin = (0., 0.);
        let (mut backend, store) = case.prepare(dpr);
        let svg = backend.export_svg(&store);
        let (cols, rows) = ((width as f32 * dpr) as usize, (100. * dpr) as usize);
        let rgba = parity_support::rasterize_svg_transformed(
            &svg,
            cols as u32,
            rows as u32,
            tiny_skia::Transform::from_scale(dpr, dpr),
        );
        let alpha = |x, y| rgba[(y * cols + x) * 4 + 3];
        let right = (1..=4).map(|i| alpha(cols - i, rows / 2)).collect::<Vec<_>>();
        let base = (1..=16).map(|i| alpha(cols / 2, rows - i)).collect::<Vec<_>>();
        eprintln!("DPR {dpr}, width {width}: right {right:?}, base {base:?}");
        if right != [255, 0, 0, 0]
            || base
                .iter()
                .enumerate()
                .any(|(i, &a)| a != if i < (4. * dpr) as usize { 255 } else { 0 })
        {
            failures.push((dpr, width));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn subpixel_pens_keep_the_entire_base() {
    use nativeview_tables::shape::CornerSpec;
    let c = CornerSpec::superellipse(20., 2.);
    let mut errors = Vec::new();
    for w in [0.0004, 0.0014] {
        let shot = Case::shape(390., 100., BoxShape::corners(c, c, c, c), [w, w, 12., w]).shoot();
        let wrong = (24..366)
            .filter(|&x| (85..100).any(|y| shot.alpha(x, y) != if y < 88 { 0 } else { 255 }))
            .count();
        if wrong != 0 {
            errors.push((w, wrong));
        }
    }
    assert!(errors.is_empty(), "wrong columns {errors:?}");
}

#[test]
fn nested_cubic_rings_keep_their_winding_and_reuse_the_first_export() {
    for count in [128, 256, 512] {
        let case = Case::shape(1000., 1000., border_support::nested_rings(count, true), [1., 1., 12., 1.]);
        let (mut backend, store) = case.prepare(1.);
        let start = std::time::Instant::now();
        let mut svg = backend.export_svg(&store);
        let cold = start.elapsed();
        let first = svg.clone();
        let start = std::time::Instant::now();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        eprintln!(
            "{count} rings: cold {cold:.2?}, warm {:.2?}, {} warm allocations",
            start.elapsed(),
            stats.allocs
        );
        assert_eq!(stats.allocs, 0);
        assert_eq!(first, svg);
        let (w, h) = case.pixels();
        let rgba = parity_support::rasterize_svg_rgba(&svg, w as u32, h as u32);
        let shot = border_support::Shot { svg, w, rgba };
        assert_eq!(shot.alpha(500, 999), 255);
        assert_eq!(shot.alpha(500, 0), 255);
        assert_eq!(shot.alpha(500, 1000), 0);
        assert_eq!(shot.alpha(0, 0), 0);
    }
}

#[test]
fn reflex_join_crossing_an_axis_uses_both_ellipses_in_either_winding() {
    let [a, b] = [
        "M0 0H44L80 96L116 0H160V160H0Z",
        "M0 0V160H160V0H116L80 96L44 0Z",
    ].map(|d| Case::shape(160., 160., BoxShape::from_svg_path(d), [24., 6., 2., 12.]).shoot());
    assert!(difference(&a, &b) <= 1);
    // The two flanks meet below the tip with a 24px vertical radius.
    for x in 79..=80 {
        assert_eq!(a.alpha(x, 118), 255);
        assert_eq!(a.alpha(x, 120), 0);
    }
}

#[test]
fn stacked_bars_keep_their_own_widths_in_both_directions() {
    let path = "M0 0H160V50H0Z M0 54V104H160V54Z M0 110H160V160H0Z";
    for widths in [[1., 1., 24., 1.], [24., 1., 1., 1.]] {
        let shot = Case::shape(160., 160., BoxShape::from_svg_path(path), widths).shoot();
        for top in [0, 54, 110] {
            for x in 1..159 {
                assert_eq!(shot.column(x, top..top + 25), widths[0]);
                assert_eq!(shot.column(x, top + 25..top + 50), widths[2]);
            }
        }
    }
}

#[test]
fn nonfinite_widths_leave_no_trace_in_the_other_sides() {
    let render = |w| Case::shape(100., 100., l_shape(), [w, 24., 1., 1.]).shoot();
    let reference = render(0.);
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(difference(&render(invalid), &reference), 0);
    }
}

#[test]
fn dense_nonzero_exports_reuse_their_pens() {
    use std::time::Instant;

    for (_, name, case) in border_support::dense_pens() {
        let (mut backend, store) = case.prepare(1.);
        let start = Instant::now();
        let mut svg = backend.export_svg(&store);
        let cold = start.elapsed();
        let first = svg.clone();
        let start = Instant::now();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        eprintln!("{name}: {} bytes, cold {cold:.3?}, warm {:.3?}, {} allocs", svg.len(), start.elapsed(), stats.allocs);
        assert_eq!(stats.allocs, 0);
        assert!(first == svg, "{name} changed after warming the cache");
    }
}
