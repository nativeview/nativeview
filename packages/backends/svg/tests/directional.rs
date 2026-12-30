//! Directional filters in the exported document, measured after rasterization.
#![cfg(not(target_arch = "wasm32"))]

mod parity_support;

use nativeview_abi::ColorRgba;
use nativeview_backend_svg::{SvgDocumentBuffers, SvgReplaySink};
use nativeview_compositor::ReplaySink;
use nativeview_engine::LayoutRect;
use nativeview_store::Rgba;
use nativeview_tables::filter::{Filter, FilterList};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{BlendMode, CornerCurve, MaskImage};
use parity_support::rasterize_svg_rgba;
use usvg::roxmltree::Document;

const DOT: LayoutRect = LayoutRect { x: 61.0, y: 61.0, width: 6.0, height: 6.0 };

fn document(draw: impl FnOnce(&mut SvgReplaySink<'_>)) -> String {
    let mut buffers = SvgDocumentBuffers::new();
    buffers.set_id_prefix("test-");
    draw(&mut SvgReplaySink::new(&mut buffers, 1.0));
    let mut svg = String::new();
    buffers.finish_into(128.0, 128.0, None, false, &mut svg);
    Document::parse(&svg).expect("well-formed XML");
    svg
}

fn dot(angle: f32, blur: f32, size: f32) -> String {
    document(|sink| {
        sink.push_filter(&FilterList::from([Filter::DirectionalBlur { angle, blur }]).lower());
        let at = 64.0 - size / 2.0;
        sink.paint_backdrop(LayoutRect { x: at, y: at, width: size, height: size }, ColorRgba::WHITE);
        sink.pop_filter();
    })
}

// Resolve covariance in the requested basis. The old independent X and Y kernels had the
// right diagonal entries, but no cross term and consequently a broad transverse profile.
fn moments(svg: &str, angle: f32) -> (f64, f64, f64, f64) {
    let (sin, cos) = f64::from(angle).to_radians().sin_cos();
    let mut mass = 0.0;
    let (mut u, mut v, mut uu, mut vv, mut uv) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let rgba = rasterize_svg_rgba(svg, 128, 128);
    for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let a = f64::from(pixel[3]) / 255.0;
        let x = (i % 128) as f64 + 0.5 - 64.0;
        let y = (i / 128) as f64 + 0.5 - 64.0;
        let (p, q) = (cos * x + sin * y, -sin * x + cos * y);
        mass += a;
        u += p * a;
        v += q * a;
        uu += p * p * a;
        vv += q * q * a;
        uv += p * q * a;
    }
    assert!(mass > 0.0 && u.hypot(v) < mass * 0.4, "mass={mass}, center=({}, {}) {svg}", u / mass, v / mass);
    (mass, uu / mass, vv / mass, uv / mass)
}

#[test]
fn directional_gaussian_has_rank_one_added_covariance_at_every_orientation() {
    for angle in [0.0, 30.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0, -30.0, -135.0, 721.25] {
        let svg = dot(angle, 10.0, 6.0);
        let (mass, along, cross, skew) = moments(&svg, angle);
        assert!(
            (31.0..41.0).contains(&mass)
                && (84.0..118.0).contains(&along)
                && (2.5..4.5).contains(&cross)
                && skew.abs() < 1.0,
            "angle={angle} mass={mass} parallel={along} transverse={cross} mixed={skew} {svg}"
        );
    }
}

#[test]
fn small_sources_keep_their_tails_even_when_sigma_exceeds_the_box() {
    for angle in [0.0, 45.0, 90.0, -30.0] {
        let svg = dot(angle, 8.0, 2.0);
        let (mass, along, cross, _) = moments(&svg, angle);
        assert!(mass > 3.0 && along > 47.0 && cross < 1.5, "angle={angle} {mass} {along} {cross} {svg}");
    }
}

#[test]
fn cardinal_angles_use_one_exact_axis_and_angles_repeat_modulo_half_a_turn() {
    for angle in [0., 90., 180., 270., 360., -90., -180., 900000.] {
        let svg = dot(angle, 32.0, 6.0);
        let pair = if angle % 180.0 == 0.0 { "32 0" } else { "0 32" };
        assert!(svg.contains(&format!("stdDeviation=\"{pair}\"")) && !svg.contains("rotate("), "{svg}");
        assert_eq!(svg.matches("filter=\"url(").count(), 1);
    }
    for angle in [30., 45., 89.999, -45., -30.] {
        let svg = dot(angle, 10.0, 6.0);
        assert!(svg.contains("stdDeviation=\"10 0\"") && svg.contains("rotate("), "{svg}");
    }
    assert_eq!(dot(30., 10., 6.), dot(-150., 10., 6.));
    assert_eq!(dot(135., 10., 6.), dot(315., 10., 6.));
}

#[test]
fn lowering_rejects_bad_sigmas_and_sanitizes_non_finite_directions() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(dot(bad, 4., 6.), dot(0., 4., 6.));
        assert_eq!(dot(45., bad, 6.), dot(0., 0., 6.));
    }
    for blur in [0., -0., -1.] {
        let svg = dot(45., blur, 6.);
        assert!(!svg.contains("<filter") && !svg.contains("rotate("));
        assert_eq!(moments(&svg, 0.).0, 36.);
    }
}

#[test]
fn pipeline_runs_inside_out_through_clip_mask_transform_and_opacity() {
    let stages = FilterList::from([
        Filter::Blur(1.25),
        Filter::DirectionalBlur { angle: 30., blur: 5. },
        Filter::DropShadow { x: 4., y: -3., blur: 2., spread: 1., color: Rgba::BLACK },
        Filter::Saturate(0.5),
        Filter::DirectionalBlur { angle: -45., blur: 3. },
        Filter::DirectionalBlur { angle: 90., blur: 2. },
    ])
    .lower();
    let svg = document(|s| {
        s.push_blend_mode(BlendMode::Multiply);
        s.push_opacity(0.5);
        s.push_mask_layer(
            LayoutRect { x: 0., y: 0., width: 128., height: 128. },
            &MaskImage::linear(
                0.,
                [GradientStop::new(0., ColorRgba::WHITE), GradientStop::new(1., ColorRgba::WHITE)],
            ),
        );
        s.push_filter(&stages);
        s.push_transform([1., 0., 0., 1., 60., 60.]);
        let r = LayoutRect { x: 0., y: 0., width: 8., height: 8. };
        s.push_clip_curved(r, 2., CornerCurve::Continuous);
        s.paint_backdrop(r, ColorRgba::WHITE);
        s.pop_clip();
        s.pop_transform();
        s.pop_filter();
        s.pop_mask_layer();
        s.pop_opacity();
        s.pop_blend_mode();
        s.paint_backdrop(LayoutRect { x: 0., y: 0., width: 1., height: 1. }, ColorRgba::BLACK);
    });
    let doc = Document::parse(&svg).unwrap();
    let root = doc.root_element();
    let painted = root
        .descendants()
        .find(|n| {
            n.attribute("fill") == Some("#ffffff") && n.ancestors().any(|a| a.has_attribute("clip-path"))
        })
        .unwrap();
    let stack: Vec<_> = painted
        .ancestors()
        .filter_map(|n| n.attribute("filter"))
        .map(|url| {
            let id = url.strip_prefix("url(#").unwrap().strip_suffix(')').unwrap();
            root.descendants().find(|n| n.attribute("id") == Some(id)).unwrap()
        })
        .collect();
    let kernels: Vec<_> =
        stack.iter().flat_map(|f| f.children().filter_map(|p| p.attribute("stdDeviation"))).collect();
    assert_eq!(kernels, ["1.25", "5 0", "2", "3 0", "0 2"], "{svg}");
    let shadow = stack.iter().find(|f| f.descendants().any(|p| p.has_tag_name("feOffset"))).unwrap();
    assert!(shadow.children().any(|p| p.has_tag_name("feColorMatrix") && p.attribute("in") == Some("s0")));
    assert!(root.last_element_child().unwrap().has_tag_name("rect"));
    assert!(svg.contains("mix-blend-mode:multiply") && svg.contains("opacity=\"0.5\""));
    let pixels = rasterize_svg_rgba(&svg, 128, 128);
    assert_eq!(pixels[3], 255);
    assert!((1..=128).contains(&pixels[4 * (64 * 128 + 64) + 3]), "{svg}");
}

#[test]
fn nested_transformed_sources_contribute_to_filter_bounds_and_balance() {
    let svg = document(|s| {
        s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: 45., blur: 4. }]).lower());
        for shift in [-40., 40.] {
            s.push_transform([1., 0., 0., 1., shift, 0.]);
            s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: -45., blur: 4. }]).lower());
            s.paint_backdrop(DOT, ColorRgba::WHITE);
            s.pop_filter();
            s.pop_transform();
        }
        // finish_into must close the outer filter.
    });
    let rgba = rasterize_svg_rgba(&svg, 128, 128);
    for x in [24, 104] {
        assert!(rgba[4 * (64 * 128 + x) + 3] > 45, "{svg}");
    }
    assert_eq!(svg.matches("filter=\"url(").count(), 3);
    assert!(svg.matches("<filter ").count() <= 2, "{svg}");
}

#[test]
fn large_offsets_cannot_crop_the_original_graphic_out_of_the_filter_region() {
    for x in [f32::MAX, -f32::MAX] {
        let svg = document(|s| {
            s.push_filter(
                &FilterList::from([Filter::DropShadow { x, y: x, blur: 1., spread: 0., color: Rgba::BLACK }])
                    .lower(),
            );
            s.paint_backdrop(DOT, ColorRgba::WHITE);
        });
        let doc = Document::parse(&svg).unwrap();
        let f = doc.descendants().find(|p| p.has_tag_name("filter")).unwrap();
        let bound = |name| f.attribute(name).unwrap().parse::<f32>().unwrap();
        assert_eq!(f.attribute("filterUnits"), Some("userSpaceOnUse"));
        assert!(bound("x") <= DOT.x && bound("x") + bound("width") >= DOT.x + DOT.width, "{svg}");
        assert!(bound("y") <= DOT.y && bound("y") + bound("height") >= DOT.y + DOT.height, "{svg}");
    }
}

#[test]
fn common_basis_runs_share_a_graph_and_preserve_distinct_stages() {
    let svg = document(|s| {
        let stages = FilterList::from([
            Filter::DirectionalBlur { angle: 30., blur: 4. },
            Filter::DirectionalBlur { angle: 210., blur: 2. },
            Filter::Dilate { x: 1., y: 2. },
            Filter::Erode { x: 1., y: 1. },
            Filter::DirectionalBlur { angle: -30., blur: 3. },
            Filter::DirectionalBlur { angle: 150., blur: 2. },
            Filter::DropShadow { x: -1., y: 1., blur: 0., spread: -1., color: Rgba::BLACK },
            Filter::Opacity(0.5),
        ])
        .lower();
        s.push_filter(&stages);
        s.paint_backdrop(DOT, ColorRgba::WHITE);
        s.pop_filter();
    });
    let doc = Document::parse(&svg).unwrap();
    let graphs: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("filter")).collect();
    assert_eq!(graphs.len(), 4, "{svg}");
    for graph in graphs {
        let mut results = std::collections::HashSet::from(["SourceGraphic", "SourceAlpha"]);
        for node in graph.descendants().filter(|p| p.is_element()) {
            for name in ["in", "in2"] {
                if let Some(input) = node.attribute(name) {
                    assert!(results.contains(input), "unresolved {input} {svg}");
                }
            }
            if let Some(result) = node.attribute("result") {
                assert!(results.insert(result), "duplicate result {result} {svg}");
            }
        }
    }
    assert_eq!(svg.matches("operator=\"erode\"").count(), 2);
    assert_eq!(svg.matches("operator=\"dilate\"").count(), 1);
}

#[test]
fn directional_filter_keeps_shape_geometry_outside_the_layout_box() {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_svg::SvgBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::filter::FilterListRes;
    use nativeview_tables::shape::{BoxShape, BoxShapeRes};
    use nativeview_tables::tables::{Layout, Visual};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(128.)).height(Length::points(128.));
    let node = tx.create();
    tx.edit::<Layout>(node).width(Length::points(8.)).height(Length::points(8.));
    let shape = BoxShapeRes(BoxShape::circle(64., 64., 4.));
    let filter = FilterListRes(FilterList::from([Filter::DirectionalBlur { angle: 30., blur: 4. }]));
    tx.edit::<Visual>(node).background(Rgba::WHITE).border_shape(Some(&shape)).filter(Some(&filter));
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 128., height: 128., scale_factor: 1. });
    backend.commit(&store, &changes).unwrap();
    let svg = backend.export_svg(&store);
    let (mass, along, cross, _) = moments(&svg, 30.);
    assert!(mass > 40. && along > 15. && cross < 6., "{mass} {along} {cross} {svg}");
}

#[test]
fn clamped_source_coords_and_huge_unions_keep_valid_filter_regions() {
    // 1. The filter must cover the surviving portion of a partially clipped rect.
    let far = LayoutRect { x: 999_975., y: 10., width: 50., height: 50. };
    let svg_far = document(|s| {
        s.push_filter(&FilterList::from([Filter::Blur(2.)]).lower());
        s.paint_backdrop(far, ColorRgba::WHITE);
        s.pop_filter();
    });
    let doc_far = Document::parse(&svg_far).unwrap();
    let f = doc_far.descendants().find(|n| n.has_tag_name("filter")).unwrap();
    let r = doc_far.descendants().find(|n| n.has_tag_name("rect")).unwrap();
    let attr = |n: usvg::roxmltree::Node<'_, '_>, k| n.attribute(k).unwrap().parse::<f32>().unwrap();
    let (fx, fy, fw, fh) = (attr(f, "x"), attr(f, "y"), attr(f, "width"), attr(f, "height"));
    let (rx, ry, rw, rh) = (attr(r, "x"), attr(r, "y"), attr(r, "width"), attr(r, "height"));
    assert_eq!(rw, 25., "{svg_far}");
    assert!(
        fx <= rx && fx + fw >= rx + rw && fy <= ry && fy + fh >= ry + rh,
        "filter region [{fx}..{}, {fy}..{}] disjoint from rect [{rx}..{}, {ry}..{}]: {svg_far}",
        fx + fw,
        fy + fh,
        rx + rw,
        ry + rh
    );

    // 2. A fully excluded source contributes no area. A huge source spanning the safe
    // range must still have a valid rotated filter.
    for x in [2e6, -2e6, 1e20, -1e20] {
        let outside = document(|s| {
            s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: 45., blur: 2. }]).lower());
            s.paint_backdrop(LayoutRect { x, ..far }, ColorRgba::WHITE);
            s.pop_filter();
        });
        assert!(!outside.contains("<filter"), "{outside}");
        assert!(rasterize_svg_rgba(&outside, 128, 128).iter().all(|&b| b == 0));
    }
    let huge = LayoutRect { x: -1e20, y: 0., width: 2e20, height: 50. };
    let svg_rot = document(|s| {
        s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: 45., blur: 2. }]).lower());
        s.paint_backdrop(huge, ColorRgba::WHITE);
        s.pop_filter();
    });
    let doc_rot = Document::parse(&svg_rot).unwrap();
    let f_rot = doc_rot.descendants().find(|n| n.has_tag_name("filter")).unwrap();
    let (rw_rot, rh_rot) = (attr(f_rot, "width"), attr(f_rot, "height"));
    assert!(rw_rot > 50. && rh_rot > 50., "collapsed filter region ({rw_rot}x{rh_rot}): {svg_rot}");

    // 3. Visible rect unioned with +/-2e38 extremes must not overflow union or drop the visible rect.
    let svg_union = document(|s| {
        s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: 45., blur: 2. }]).lower());
        s.paint_backdrop(LayoutRect { x: -2e38, y: 20., width: 10., height: 10. }, ColorRgba::WHITE);
        s.paint_backdrop(LayoutRect { x: 2e38, y: 20., width: 10., height: 10. }, ColorRgba::WHITE);
        s.paint_backdrop(LayoutRect { x: 20., y: 20., width: 20., height: 20. }, ColorRgba::WHITE);
        s.pop_filter();
    });
    let doc_u = Document::parse(&svg_union).unwrap();
    let f_u = doc_u.descendants().find(|n| n.has_tag_name("filter")).unwrap();
    assert!(attr(f_u, "width") > 0. && attr(f_u, "height") > 0., "{svg_union}");
    let rgba = rasterize_svg_rgba(&svg_union, 128, 128);
    assert!(
        rgba[4 * (30 * 128 + 30) + 3] > 100,
        "visible rect inside filter was clipped/dropped after huge union: {svg_union}"
    );
}

#[test]
fn near_cardinal_directional_blur_avoids_noop_rotate_groups() {
    for angle in [1e-8, -1e-8, 180. + 1e-8] {
        let svg = dot(angle, 10., 6.);
        assert!(
            svg.contains("stdDeviation=\"10 0\"") && !svg.contains("rotate("),
            "angle={angle} emitted noop rotate: {svg}"
        );
    }
    for angle in [90. - 1e-8, -90. + 1e-8, 270. - 1e-8] {
        let svg = dot(angle, 10., 6.);
        assert!(
            svg.contains("stdDeviation=\"0 10\"") && !svg.contains("rotate("),
            "angle={angle} emitted noop rotate: {svg}"
        );
    }
}

#[test]
fn scrolled_backgrounds_retain_both_edges_across_the_coordinate_limit() {
    let tall = LayoutRect { x: 0., y: -1_200_000., width: 128., height: 2_000_000. };
    let wide = LayoutRect { x: tall.y, y: 0., width: tall.height, height: 128. };
    for rect in [tall, wide, LayoutRect { y: -1_200_000., height: 2_400_000., ..tall }] {
        for filtered in [false, true] {
            let svg = document(|s| {
                if filtered {
                    s.push_filter(&FilterList::from([Filter::Opacity(0.5)]).lower());
                    s.push_clip(rect, 0.);
                }
                s.paint_backdrop(rect, ColorRgba::WHITE);
                if filtered {
                    s.pop_clip();
                    s.pop_filter();
                }
            });
            let rgba = rasterize_svg_rgba(&svg, 128, 128);
            let alpha = if filtered { 128 } else { 255 };
            let covered = rgba.as_chunks::<4>().0.iter().filter(|p| p[3].abs_diff(alpha) <= 1).count();
            assert_eq!(covered, 128 * 128, "{svg}");
        }
    }
}
