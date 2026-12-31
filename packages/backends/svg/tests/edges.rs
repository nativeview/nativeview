//! Boundary conditions on the public standalone document and replay APIs.
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgDocumentBuffers, SvgReplaySink};
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{CornerCurve, MaskImage, MaskMode};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_tables::transform::Mat4;
use usvg::roxmltree::Document;

const RECT: LayoutRect = LayoutRect { x: 2., y: 3., width: 30., height: 20. };

fn export(draw: impl FnOnce(&mut SvgReplaySink<'_>)) -> String {
    let mut buffers = SvgDocumentBuffers::new();
    draw(&mut SvgReplaySink::new(&mut buffers, 1.));
    let mut out = String::new();
    buffers.finish_into(128., 128., None, true, &mut out);
    assert!(!out.contains("NaN") && !out.contains("inf"), "{out}");
    Document::parse(&out).expect("document parses as XML");
    out
}

#[test]
fn homogeneous_transform_normalizes_linear_and_translation_terms() {
    let mut matrix = Mat4::from_affine_2d(&[4., 1., -2., 6., 12., 14.]).0;
    matrix[15] = 2.;
    let svg = export(|s| {
        s.push_transform_3d(matrix);
        s.paint_backdrop(RECT, ColorRgba::WHITE);
        s.pop_transform();
    });
    assert!(svg.contains("matrix(2 0.5 -1 3 6 7)"), "{svg}");
}

#[test]
fn invisible_homogeneous_planes_are_culled_and_invalid_matrices_are_inert() {
    for w in [0., -1., f32::MIN_POSITIVE] {
        let mut matrix = Mat4::IDENTITY.0;
        matrix[15] = w;
        let svg = export(|s| {
            s.push_transform_3d(matrix);
            s.paint_backdrop(RECT, ColorRgba::WHITE);
            s.pop_transform();
            s.paint_backdrop(RECT, ColorRgba::BLACK);
        });
        let tree =
            usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
        assert_eq!(tree.root().children().len(), 1, "{svg}");
    }
    for i in [0, 3, 7, 15] {
        let mut matrix = Mat4::translation(5., 8., 0.).0;
        matrix[i] = f32::NAN;
        let svg = export(|s| {
            s.push_transform_3d(matrix);
            s.paint_backdrop(RECT, ColorRgba::WHITE);
            s.pop_transform();
        });
        assert!(!svg.contains(" transform="), "{svg}");
    }
}

#[test]
fn xml_forbidden_mask_urls_never_reach_the_document() {
    for url in ["a\u{fffe}.png", "b\u{ffff}.png", "a\u{001c}.png", "bad\".png", "a'</image>"] {
        let svg = export(|s| {
            s.push_mask_layer(RECT, &MaskImage::image(url));
            s.paint_backdrop(RECT, ColorRgba::WHITE);
            s.pop_mask_layer();
        });
        assert!(!svg.contains("<image"), "{svg}");
    }
    let url = "mask?a=1&b=<value>]]>";
    let svg = export(|s| {
        s.push_mask_layer(RECT, &MaskImage::image(url));
        s.paint_backdrop(RECT, ColorRgba::WHITE);
    });
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(doc.descendants().find(|n| n.has_tag_name("image")).unwrap().attribute("href"), Some(url));
}

#[test]
fn viewport_and_empty_export_agree_even_at_numeric_limits() {
    let mut backend = SvgBackend::new();
    for size in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-8, f32::MAX] {
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: size, height: size, scale_factor: size });
        let vp = backend.viewport();
        assert!(vp.width.is_finite() && vp.width > 0. && vp.height == vp.width);
        assert!(vp.scale_factor.is_normal() && (0.001..=64.).contains(&vp.scale_factor));
        let mut out = String::new();
        SvgDocumentBuffers::new().finish_into(size, size, None, false, &mut out);
        let doc = Document::parse(&out).unwrap();
        let width: f32 = doc.root_element().attribute("width").unwrap().parse().unwrap();
        assert!(width > 0. && width == vp.width && !out.contains("<defs>"), "{out}");
    }
}

#[test]
fn tiny_draws_invalid_geometry_and_empty_scopes_do_not_leak() {
    let svg = export(|s| {
        s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle: 48., blur: 2. }]).lower());
        s.push_opacity(0.7);
        s.paint_local_op(
            &CompositorScene::new(),
            LocalPaintOp::DrawShadow {
                radius: 4.,
                offset_x: 0.,
                offset_y: 0.,
                blur_radius: f32::NAN,
                spread_radius: 0.,
                color: ColorRgba::WHITE,
                border_width: 0.,
                inset: false,
                corner_curve: CornerCurve::Continuous,
            },
            0.,
            0.,
            20.,
            20.,
        );
        s.pop_opacity();
        s.pop_filter();
        for bad in [0., -1., f32::NAN, f32::INFINITY] {
            s.paint_backdrop(LayoutRect { width: bad, ..RECT }, ColorRgba::BLACK);
        }
        s.push_opacity(f32::NAN);
        s.paint_scrollbar_thumb(RECT, f32::INFINITY, ColorRgba::BLACK);
        s.pop_opacity();
    });
    assert!(!svg.contains("<defs>") && !svg.contains("<g ") && !svg.contains(" rx="), "{svg}");
}

#[test]
fn degenerate_radial_mask_uses_the_last_stop_without_a_singular_transform() {
    let stops = [GradientStop::new(0., ColorRgba::WHITE), GradientStop::new(1., ColorRgba::BLACK)];
    for (x, y) in [(0., 1.), (1., -1.), (0., 0.)] {
        let svg = export(|s| {
            s.push_mask_layer(RECT, &MaskImage::radial(0.5, 0.5, x, y, stops).with_mode(MaskMode::Luminance));
            s.paint_backdrop(RECT, ColorRgba::WHITE);
        });
        assert!(
            svg.contains("<mask ") && !svg.contains("scale(") && svg.contains("fill=\"#000000\""),
            "{svg}"
        );
    }
}

#[test]
fn repeated_siblings_resolve_every_scoped_reference_exactly_once() {
    let prefix = "repeat-".repeat(20);
    let mut buffers = SvgDocumentBuffers::new();
    buffers.set_id_prefix(&prefix);
    let mut first = String::new();
    for _ in 0..2 {
        buffers.clear();
        let mut s = SvgReplaySink::new(&mut buffers, 1.);
        for angle in [30., -45., 30.] {
            s.push_clip_curved(RECT, 10., CornerCurve::Continuous);
            s.push_mask_layer(
                RECT,
                &MaskImage::linear(
                    45.,
                    [GradientStop::new(0., ColorRgba::WHITE), GradientStop::new(1., ColorRgba::BLACK)],
                ),
            );
            s.push_filter(&FilterList::from([Filter::DirectionalBlur { angle, blur: 2. }]).lower());
            s.paint_backdrop(RECT, ColorRgba::WHITE);
            s.pop_filter();
            s.pop_mask_layer();
            s.pop_clip();
        }
        let mut svg = String::new();
        buffers.finish_into(120., 120., None, false, &mut svg);
        let doc = Document::parse(&svg).unwrap();
        let mut ids = std::collections::HashSet::new();
        for id in doc.descendants().filter_map(|n| n.attribute("id")) {
            assert!(id.starts_with(&prefix) && ids.insert(id));
        }
        for att in doc.descendants().flat_map(|n| n.attributes()) {
            if let Some(id) = att.value().strip_prefix("url(#").and_then(|v| v.strip_suffix(')')) {
                assert!(ids.contains(id), "{id}");
            }
        }
        if first.is_empty() {
            first = svg;
        } else {
            assert_eq!(svg, first);
        }
    }
}

#[test]
fn mixed_borders_are_clipped_to_the_continuous_outer_curve() {
    use nativeview_tables::tables::{BorderCornerJoin, BorderStyle, BoxBorders};

    let render = |join: BorderCornerJoin| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(80.)).height(Length::points(80.));
        let mut sides = BoxBorders::EMPTY;
        sides.set_side_width(0, 6.);
        sides.set_side_color(0, Rgba::WHITE);
        sides.set_side_style(0, BorderStyle::Solid);
        tx.edit::<Visual>(NodeId::ROOT)
            .border_radius(32.)
            .corner_curve(CornerCurve::Continuous)
            .border_corner_join(join)
            .box_borders(Some(&sides));
        tx.commit_into(&mut changes);
        let mut backend = SvgBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 80., height: 80., scale_factor: 1. });
        backend.commit(&store, &changes).unwrap();
        let svg = backend.export_svg(&store);
        Document::parse(&svg).unwrap();
        svg
    };
    let flat_svg = render(BorderCornerJoin::FlatClip);
    let curve_svg = render(BorderCornerJoin::FollowCurve);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let raster = |svg: &str| {
            let tree =
                usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
            let mut pixmap = tiny_skia::Pixmap::new(80, 80).unwrap();
            resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
            pixmap
        };
        let flat = raster(&flat_svg);
        let curved = raster(&curve_svg);
        for pix in [&flat, &curved] {
            assert_eq!(pix.pixel(0, 0).unwrap().alpha(), 0);
            assert_eq!(pix.pixel(40, 2).unwrap().alpha(), 255);
        }
        // Default FlatClip has ZERO corner-horn pixels below the straight 6px top band,
        // whereas FollowCurve paints curved corner-arc ink down along the continuous corner.
        let flat_horns = (7..32u32)
            .flat_map(|y| (0..80u32).map(move |x| (x, y)))
            .filter(|&(x, y)| flat.pixel(x, y).unwrap().alpha() > 0)
            .count();
        let curved_horns = (7..32u32)
            .flat_map(|y| (0..80u32).map(move |x| (x, y)))
            .filter(|&(x, y)| curved.pixel(x, y).unwrap().alpha() > 0)
            .count();
        assert_eq!(flat_horns, 0, "FlatClip must paint zero corner horns below y=6: {flat_svg}");
        assert!(curved_horns > 20, "FollowCurve must paint curved corner arcs below y=6 (got {curved_horns}): {curve_svg}");
    }
}

#[test]
fn foreground_plugins_cannot_inherit_each_others_clip_stack() {
    use nativeview_backend_svg::{
        CompositorTableSystem, SvgPaintPhase, SvgPainter, SvgTableRegistry, SvgTableSystem,
    };
    use nativeview_store::{NvTable, TableSlot};

    struct Plugin(TableSlot);
    impl CompositorTableSystem for Plugin {
        fn slot(&self) -> TableSlot {
            self.0
        }
    }
    impl SvgTableSystem for Plugin {
        fn paint(&self, _: &NodeStore, _: NodeId, p: &mut SvgPainter<'_>) -> bool {
            assert!(p.is_rtl() && p.is_dark_color_scheme());
            if self.0 == Layout::slot() {
                p.push_clip_rect(0., 0., 1., 1.);
                p.fill_rect(0., 0., 1., 1., ColorRgba::BLACK);
            } else {
                p.fill_circle(10., 10., 5., ColorRgba::WHITE);
                p.pop_clip();
            }
            true
        }
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(30.));
    tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
    tx.commit_into(&mut changes);
    let mut registry = SvgTableRegistry::new();
    registry.register(Plugin(Layout::slot())).register(Plugin(Visual::slot()));
    let mut buffers = SvgDocumentBuffers::new();
    let mut s = SvgReplaySink::with_plugins(&mut buffers, 1., &store, &registry);
    s.paint_local_op(
        &CompositorScene::new(),
        LocalPaintOp::Plugin {
            node_id: NodeId::ROOT,
            local_rect: RECT,
            radius: 5.,
            inherited_text_color: Rgba::BLACK,
            plugin_epoch: 0,
            phase: SvgPaintPhase::Foreground,
            is_rtl: true,
            is_dark_color_scheme: true,
        },
        0.,
        0.,
        30.,
        20.,
    );
    let mut svg = String::new();
    buffers.finish_into(100., 100., None, false, &mut svg);
    let doc = Document::parse(&svg).unwrap();
    let circle = doc.descendants().find(|n| n.has_tag_name("circle")).unwrap();
    assert!(!circle.ancestors().any(|n| n.has_attribute("clip-path")), "{svg}");
}

#[test]
fn projective_fallback_matches_subtree_center_and_jacobian() {
    let mut m = Mat4::from_affine_2d(&[4., 1., -2., 6., 12., 14.]).0;
    m[3] = 0.125;
    m[7] = -0.25;
    m[15] = 2.;
    let origin_rect = LayoutRect { x: -15., y: -10., width: 30., height: 20. };
    let svg_origin = export(|s| {
        s.push_transform_3d(m);
        s.paint_backdrop(origin_rect, ColorRgba::BLACK);
    });
    assert!(svg_origin.contains("matrix(1.625 0.0625 -0.25 3.875 6 7)"), "{svg_origin}");

    let svg_off = export(|s| {
        s.push_transform_3d(m);
        s.paint_backdrop(RECT, ColorRgba::BLACK);
    });
    assert!(!svg_off.contains("matrix(1.625 0.0625 -0.25 3.875 6 7)"), "{svg_off}");
    let doc = Document::parse(&svg_off).unwrap();
    let tf = doc.descendants().find_map(|n| n.attribute("transform")).expect("transform group");
    let nums: Vec<f64> = tf
        .strip_prefix("matrix(")
        .and_then(|v| v.strip_suffix(')'))
        .expect("matrix attr")
        .split_whitespace()
        .map(|s| s.parse::<f64>().unwrap())
        .collect();
    assert_eq!(nums.len(), 6, "{tf}");
    let (cx, cy) = (17.0f64, 13.0f64);
    let (ex, ey) = Mat4(m).map_point_2d(cx as f32, cy as f32).unwrap();
    let mx = nums[0] * cx + nums[2] * cy + nums[4];
    let my = nums[1] * cx + nums[3] * cy + nums[5];
    assert!((mx - f64::from(ex)).abs() < 0.02 && (my - f64::from(ey)).abs() < 0.02, "{tf}");
}

#[test]
fn sub_rounding_translation_omits_noop_translate_group() {
    let svg_noop = export(|s| {
        s.push_transform([1., 0., 0., 1., 1e-4, -4e-4]);
        s.paint_backdrop(RECT, ColorRgba::WHITE);
        s.pop_transform();
    });
    assert!(!svg_noop.contains("translate(0 0)") && !svg_noop.contains(" transform="), "{svg_noop}");

    let svg_real = export(|s| {
        s.push_transform([1., 0., 0., 1., 1e-3, 0.]);
        s.paint_backdrop(RECT, ColorRgba::WHITE);
        s.pop_transform();
    });
    assert!(svg_real.contains("transform=\"translate(0.001 0)\""), "{svg_real}");
}

#[test]
fn border_style_none_and_non_finite_shadow_border_width_skip_flushing_scopes() {
    use nativeview_tables::shape::{BoxShape, BoxShapeRes};
    use nativeview_tables::tables::BorderStyle;

    // Seed a real CompositorScene containing a shape at arena index 0.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(30.)).height(Length::points(20.));
        let shape = BoxShapeRes(BoxShape::circle(10., 10., 8.));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE).border_shape(Some(&shape));
        tx.commit_into(&mut changes);
    }
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 30., height: 20., scale_factor: 1. });
    backend.commit(&store, &changes).unwrap();
    let scene = backend.compositor();
    assert!(scene.arenas().shape(0).is_some());

    let svg = export(|s| {
        s.push_opacity(0.5);
        s.push_filter(&FilterList::from([Filter::Blur(2.)]).lower());
        s.paint_local_op(
            scene,
            LocalPaintOp::StrokeRoundedRect {
                local_rect: RECT,
                radius: 4.,
                width: 2.,
                color: ColorRgba::WHITE,
                corner_curve: CornerCurve::Circular,
                border_style: BorderStyle::None,
            },
            0.,
            0.,
            30.,
            20.,
        );
        s.paint_local_op(
            scene,
            LocalPaintOp::StrokeShape {
                local_rect: RECT,
                shape_idx: 0,
                width: 2.,
                inset_px: 0.,
                color: ColorRgba::WHITE,
                border_style: BorderStyle::None,
            },
            0.,
            0.,
            30.,
            20.,
        );
        for bw in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for inset in [false, true] {
                s.paint_local_op(
                    scene,
                    LocalPaintOp::DrawShadow {
                        radius: 4.,
                        offset_x: 0.,
                        offset_y: 2.,
                        blur_radius: 4.,
                        spread_radius: 0.,
                        color: ColorRgba::BLACK,
                        border_width: bw,
                        inset,
                        corner_curve: CornerCurve::Circular,
                    },
                    0.,
                    0.,
                    30.,
                    20.,
                );
            }
        }
        s.pop_filter();
        s.pop_opacity();
    });
    assert!(!svg.contains("<defs>") && !svg.contains("<g ") && !svg.contains("opacity=\"0.5\""), "{svg}");
}
