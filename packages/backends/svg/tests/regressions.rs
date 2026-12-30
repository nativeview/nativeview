//! Pixel-rasterized `resvg`/`usvg` regression tests for per-side asymmetric borders,
//! off-origin 3D perspective transforms, and high-aspect radial gradients/masks.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgDocumentBuffers, SvgReplaySink};
use nativeview_compositor::ReplaySink;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, BoxBorders, CornerCurve, Layout, MaskImage, MaskMode,
    Position, Transform, Visual,
};
use nativeview_tables::transform::Mat4;
use usvg::roxmltree::Document;

fn render_pixmap(svg: &str, w: u32, h: u32) -> tiny_skia::Pixmap {
    assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
    Document::parse(svg).expect("well-formed XML");
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .expect("usvg parse SVG");
    let mut pixmap = tiny_skia::Pixmap::new(w, h).expect("allocate pixmap");
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    pixmap
}

fn export_sink(w: f32, h: f32, draw: impl FnOnce(&mut SvgReplaySink<'_>)) -> String {
    let mut buffers = SvgDocumentBuffers::new();
    draw(&mut SvgReplaySink::new(&mut buffers, 1.));
    let mut out = String::new();
    buffers.finish_into(w, h, None, true, &mut out);
    out
}

#[test]
fn non_uniform_continuous_rrect_border_has_zero_ink_on_zero_width_sides() {
    for style in [BorderStyle::Solid, BorderStyle::Dashed] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(80.)).height(Length::points(80.));
        let mut sides = BoxBorders::EMPTY;
        sides.set_side_width(0, 6.);
        sides.set_side_color(0, Rgba::WHITE);
        sides.set_side_style(0, style);
        tx.edit::<Visual>(NodeId::ROOT)
            .border_radius(32.)
            .corner_curve(CornerCurve::Continuous)
            .box_borders(Some(&sides));
        tx.commit_into(&mut changes);
        let mut backend = SvgBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 80., height: 80., scale_factor: 1. });
        backend.commit(&store, &changes).unwrap();
        let svg = backend.export_svg(&store);
        let pixmap = render_pixmap(&svg, 80, 80);
        assert_eq!(pixmap.pixel(0, 0).unwrap().alpha(), 0, "{style:?} {svg}");
        assert!(
            (30..50).any(|x| pixmap.pixel(x, 2).unwrap().alpha() > 200),
            "top border missing for {style:?}: {svg}"
        );
        for y in 36..80 {
            for x in 3..7 {
                assert_eq!(pixmap.pixel(x, y).unwrap().alpha(), 0, "left bleed ({x},{y}) {style:?} {svg}");
                assert_eq!(
                    pixmap.pixel(79 - x, y).unwrap().alpha(),
                    0,
                    "right bleed ({},{y}) {style:?} {svg}",
                    79 - x
                );
            }
        }
        for y in 41..80 {
            for x in [0, 1, 2, 77, 78, 79] {
                assert_eq!(pixmap.pixel(x, y).unwrap().alpha(), 0, "wall bleed ({x},{y}) {style:?} {svg}");
            }
        }
        for x in 0..80 {
            for y in 74..80 {
                assert_eq!(pixmap.pixel(x, y).unwrap().alpha(), 0, "bottom bleed ({x},{y}) {style:?} {svg}");
            }
        }
    }
}

#[test]
fn single_side_sharp_callout_and_hairline_borders_emit_zero_phantom_sides() {
    // 1. 4px left callout on 400x40 sharp box (Solid and Dashed).
    for style in [BorderStyle::Solid, BorderStyle::Dashed] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.)).height(Length::points(40.));
        let mut sides = BoxBorders::EMPTY;
        sides.set_side_width(3, 4.);
        sides.set_side_color(3, Rgba::WHITE);
        sides.set_side_style(3, style);
        tx.edit::<Visual>(NodeId::ROOT).box_borders(Some(&sides));
        tx.commit_into(&mut changes);
        let mut backend = SvgBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400., height: 40., scale_factor: 1. });
        backend.commit(&store, &changes).unwrap();
        let svg = backend.export_svg(&store);
        let pixmap = render_pixmap(&svg, 400, 40);
        assert!(
            (0..40).any(|y| pixmap.pixel(2, y).unwrap().alpha() == 255),
            "left callout missing {style:?}: {svg}"
        );
        for y in 0..40 {
            for x in 4..400 {
                assert_eq!(
                    pixmap.pixel(x, y).unwrap().alpha(),
                    0,
                    "phantom pixel at ({x},{y}) for left callout {style:?}: {svg}"
                );
            }
        }
    }

    // 2. 1px bottom hairline on 400x40 sharp box.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.)).height(Length::points(40.));
    let mut sides = BoxBorders::EMPTY;
    sides.set_side_width(2, 1.);
    sides.set_side_color(2, Rgba::WHITE);
    sides.set_side_style(2, BorderStyle::Solid);
    tx.edit::<Visual>(NodeId::ROOT).box_borders(Some(&sides));
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400., height: 40., scale_factor: 1. });
    backend.commit(&store, &changes).unwrap();
    let svg = backend.export_svg(&store);
    let pixmap = render_pixmap(&svg, 400, 40);
    assert_eq!(pixmap.pixel(200, 39).unwrap().alpha(), 255, "{svg}");
    for y in 0..39 {
        for x in 0..400 {
            assert_eq!(pixmap.pixel(x, y).unwrap().alpha(), 0, "phantom pixel at ({x},{y}): {svg}");
        }
    }
}

#[test]
fn thick_asymmetric_borders_never_bleed_into_content_box() {
    for radius in [0., 10.] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(100.)).height(Length::points(100.));
        let mut sides = BoxBorders::EMPTY;
        let colors = [
            Rgba::rgb(255, 0, 0),
            Rgba::rgb(0, 255, 0),
            Rgba::rgb(0, 0, 255),
            Rgba::rgb(255, 255, 0),
        ];
        for (i, w) in [40., 40., 4., 4.].into_iter().enumerate() {
            sides.set_side_width(i, w);
            sides.set_side_color(i, colors[i]);
            sides.set_side_style(i, BorderStyle::Solid);
        }
        tx.edit::<Visual>(NodeId::ROOT).border_radius(radius).box_borders(Some(&sides));
        tx.commit_into(&mut changes);
        let mut backend = SvgBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 100., height: 100., scale_factor: 1. });
        backend.commit(&store, &changes).unwrap();
        let svg = backend.export_svg(&store);
        let pixmap = render_pixmap(&svg, 100, 100);
        // Content box is [4, 60] x [40, 96]; for r=10 the inner BL corner has radius 6 at (10, 90).
        for y in 40..96 {
            for x in 4..60 {
                if radius > 0. && x < 10 && y >= 90 {
                    let dx = (x as f32 + 0.5) - 10.0;
                    let dy = (y as f32 + 0.5) - 90.0;
                    if dx * dx + dy * dy >= 25.0 {
                        continue;
                    }
                }
                assert_eq!(
                    pixmap.pixel(x, y).unwrap().alpha(),
                    0,
                    "content box bleed at ({x},{y}) r={radius}: {svg}"
                );
            }
        }
        assert_eq!(pixmap.pixel(50, 20).unwrap().red(), 255, "{svg}");
        assert_eq!(pixmap.pixel(80, 50).unwrap().green(), 255, "{svg}");
        assert_eq!(pixmap.pixel(30, 98).unwrap().blue(), 255, "{svg}");
        assert_eq!(pixmap.pixel(2, 70).unwrap().red(), 255, "{svg}");
    }
}

#[test]
fn non_uniform_box_shape_border_keeps_geometry_outside_rect_and_zero_width_sides_empty() {
    // 1. Circle shape positioned outside its 8x8 layout rect with top-only border.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(128.)).height(Length::points(128.));
    let node = tx.create();
    tx.edit::<Layout>(node).width(Length::points(8.)).height(Length::points(8.));
    let shape = BoxShapeRes(BoxShape::circle(64., 64., 20.));
    let mut sides = BoxBorders::EMPTY;
    sides.set_side_width(0, 4.);
    sides.set_side_color(0, Rgba::WHITE);
    sides.set_side_style(0, BorderStyle::Solid);
    tx.edit::<Visual>(node).border_shape(Some(&shape)).box_borders(Some(&sides));
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 128., height: 128., scale_factor: 1. });
    backend.commit(&store, &changes).unwrap();
    let svg = backend.export_svg(&store);
    let pixmap = render_pixmap(&svg, 128, 128);
    assert_eq!(pixmap.pixel(64, 46).unwrap().alpha(), 255, "top arc clipped away: {svg}");
    assert_eq!(pixmap.pixel(64, 64).unwrap().alpha(), 0, "circle interior bled: {svg}");
    assert_eq!(pixmap.pixel(64, 82).unwrap().alpha(), 0, "bottom zero-width side drew: {svg}");

    // 2. BoxShape::Rect with top-only border must not paint left/right/bottom walls.
    let mut store2 = NodeStore::new();
    let mut changes2 = ChangeSet::default();
    let mut tx2 = store2.tx();
    tx2.edit::<Layout>(NodeId::ROOT).width(Length::points(80.)).height(Length::points(80.));
    let rect_shape = BoxShapeRes(BoxShape::Rect {
        corners: [CornerSpec::new(DimCoord::px(0.), CornerKind::Round); 4],
    });
    let mut sides2 = BoxBorders::EMPTY;
    sides2.set_side_width(0, 6.);
    sides2.set_side_color(0, Rgba::WHITE);
    sides2.set_side_style(0, BorderStyle::Solid);
    tx2.edit::<Visual>(NodeId::ROOT).border_shape(Some(&rect_shape)).box_borders(Some(&sides2));
    tx2.commit_into(&mut changes2);
    let mut backend2 = SvgBackend::new();
    backend2.set_viewport(SurfaceId::ROOT, Viewport { width: 80., height: 80., scale_factor: 1. });
    backend2.commit(&store2, &changes2).unwrap();
    let svg2 = backend2.export_svg(&store2);
    let pixmap2 = render_pixmap(&svg2, 80, 80);
    assert_eq!(pixmap2.pixel(40, 3).unwrap().alpha(), 255, "{svg2}");
    for y in 7..80 {
        for x in 0..80 {
            assert_eq!(pixmap2.pixel(x, y).unwrap().alpha(), 0, "shape wall bleed ({x},{y}): {svg2}");
        }
    }
}

#[test]
fn perspective_rotate_y_off_origin_cards_render_at_expected_center_not_culled() {
    let render_card = |vw: u32, vh: u32, x: f32, y: f32, w: f32, h: f32| -> (String, tiny_skia::Pixmap) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw as f32))
            .height(Length::points(vh as f32));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(x))
            .inset_top(Length::points(y))
            .width(Length::points(w))
            .height(Length::points(h));
        tx.edit::<Visual>(card).background(Rgba::WHITE);
        tx.edit::<Transform>(card).perspective(300.).rotate_y(45.);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        let mut backend = SvgBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: vw as f32, height: vh as f32, scale_factor: 1. },
        );
        backend.commit(&store, &changes).unwrap();
        let svg = backend.export_svg(&store);
        let pixmap = render_pixmap(&svg, vw, vh);
        (svg, pixmap)
    };

    let opaque_bbox = |pixmap: &tiny_skia::Pixmap| -> Option<(u32, u32, u32, u32)> {
        let (w, h) = (pixmap.width(), pixmap.height());
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let mut any = false;
        for y in 0..h {
            for x in 0..w {
                if pixmap.pixel(x, y).unwrap().alpha() > 128 {
                    any = true;
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        any.then_some((x0, y0, x1, y1))
    };

    // (a) 200x100 card at (400, 200): w(0,0) < 0, MUST render visibly centered near (500, 250).
    let (svg_a, pix_a) = render_card(800, 400, 400., 200., 200., 100.);
    let (ax0, ay0, ax1, ay1) = opaque_bbox(&pix_a).unwrap_or_else(|| panic!("card A culled: {svg_a}"));
    let acx = (ax0 + ax1) as f32 * 0.5;
    let acy = (ay0 + ay1) as f32 * 0.5;
    let aw = (ax1 - ax0 + 1) as f32;
    let ah = (ay1 - ay0 + 1) as f32;
    assert!((acx - 500.).abs() < 2.5 && (acy - 250.).abs() < 2.5, "center=({acx},{acy}) {svg_a}");
    assert!((aw - 141.4).abs() < 4.0 && (ah - 100.).abs() < 4.0, "size=({aw},{ah}) {svg_a}");

    // (b) 100x100 card at (150, 50): MUST stay centered near (200, 100) without 3.58x stretch.
    let (svg_b, pix_b) = render_card(400, 200, 150., 50., 100., 100.);
    let (bx0, by0, bx1, by1) = opaque_bbox(&pix_b).unwrap_or_else(|| panic!("card B culled: {svg_b}"));
    let bcx = (bx0 + bx1) as f32 * 0.5;
    let bcy = (by0 + by1) as f32 * 0.5;
    let bw = (bx1 - bx0 + 1) as f32;
    let bh = (by1 - by0 + 1) as f32;
    assert!((bcx - 200.).abs() < 2.5 && (bcy - 100.).abs() < 2.5, "center=({bcx},{bcy}) {svg_b}");
    assert!((bw - 70.7).abs() < 4.0 && (bh - 100.).abs() < 4.0, "size=({bw},{bh}) {svg_b}");
}

#[test]
fn near_singular_3d_transform_overflow_culls_cleanly_instead_of_identity() {
    let mut const_w = Mat4::IDENTITY.0;
    const_w[0] = 1e35;
    const_w[15] = 2e-6;

    let mut varying_w = Mat4::IDENTITY.0;
    varying_w[0] = 1e35;
    varying_w[3] = 1e-6;
    varying_w[15] = 2e-6;

    for matrix in [const_w, varying_w] {
        let svg = export_sink(128., 128., |s| {
            s.push_transform_3d(matrix);
            s.paint_backdrop(LayoutRect { x: 20., y: 20., width: 40., height: 40. }, ColorRgba::WHITE);
            s.pop_transform();
        });
        let pixmap = render_pixmap(&svg, 128, 128);
        assert!(
            pixmap.pixels().iter().all(|p| p.alpha() == 0),
            "overflowing 3D transform rendered instead of culling: {svg}"
        );
    }
}

#[test]
fn high_aspect_radial_gradient_and_mask_avoid_singular_scale_transform() {
    let stops = [
        GradientStop::new(0., ColorRgba::rgb(0, 0, 0)),
        GradientStop::new(1., ColorRgba::rgb(255, 255, 255)),
    ];
    for (rx, ry) in [(1e6, 1e-4), (100., 1e-5), (1e-5, 100.)] {
        let svg_mask = export_sink(40., 40., |s| {
            s.push_mask_layer(
                LayoutRect { x: 0., y: 0., width: 40., height: 40. },
                &MaskImage::radial(0.5, 0.5, rx, ry, stops).with_mode(MaskMode::Luminance),
            );
            s.paint_backdrop(LayoutRect { x: 0., y: 0., width: 40., height: 40. }, ColorRgba::rgb(0, 128, 255));
            s.pop_mask_layer();
        });
        assert!(
            !svg_mask.contains("scale(1 0)") && !svg_mask.contains("scale(0 1)"),
            "singular radial mask scale for ({rx},{ry}): {svg_mask}"
        );
        // Solid last-stop (#ffffff) luminance mask keeps the painted rect fully opaque.
        let pixmap = render_pixmap(&svg_mask, 40, 40);
        let px = pixmap.pixel(20, 20).unwrap();
        assert_eq!((px.red(), px.green(), px.blue(), px.alpha()), (0, 128, 255, 255), "{svg_mask}");
    }

    // High-aspect BoxShape with BackgroundFill::Radial (`userSpaceOnUse` rx=5e5, ry=5e-5 -> ratio 1e-10).
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(1e6)).height(Length::points(1e-4));
    let shape = BoxShapeRes(BoxShape::Rect {
        corners: [CornerSpec::new(DimCoord::px(0.), CornerKind::Round); 4],
    });
    let radial = BackgroundFillRes(BackgroundFill::radial(
        0.5,
        0.5,
        1.0,
        vec![
            GradientStop::new(0., ColorRgba::rgb(255, 0, 0)),
            GradientStop::new(1., ColorRgba::rgb(0, 128, 255)),
        ],
    ));
    tx.edit::<Visual>(NodeId::ROOT)
        .border_shape(Some(&shape))
        .background_fill(Some(&radial));
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 100., height: 100., scale_factor: 1. });
    backend.commit(&store, &changes).unwrap();
    let svg = backend.export_svg(&store);
    assert!(
        !svg.contains("scale(1 0)") && !svg.contains("scale(0 1)"),
        "singular radial shape fill scale: {svg}"
    );
}

fn scrolled_svg(scroll: f32, height: f32, style: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> String {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(100.)).height(Length::points(100.));
    let node = tx.create();
    tx.edit::<Layout>(node)
        .position(Position::Absolute)
        .inset_top(Length::points(-scroll))
        .width(Length::points(100.))
        .height(Length::points(height));
    style(&mut tx, node);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 100., height: 100., scale_factor: 1. });
    backend.commit(&store, &changes).expect("commit scrolled gradient or border");
    backend.export_svg(&store)
}

fn scrolled_box(scroll: f32, height: f32, style: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> tiny_skia::Pixmap {
    render_pixmap(&scrolled_svg(scroll, height, style), 100, 100)
}

#[test]
fn distant_box_origin_preserves_both_bottom_corners() {
    let render = |height| scrolled_box(height - 100., height, |tx, node| {
        let mut sides = BoxBorders::EMPTY;
        for (i, w) in [1., 1., 5., 1.].into_iter().enumerate() {
            sides.set_side_width(i, w);
            sides.set_side_color(i, Rgba::WHITE);
            sides.set_side_style(i, BorderStyle::Solid);
        }
        tx.edit::<Visual>(node).border_radius(20.).box_borders(Some(&sides));
    });
    let reference = render(100.);
    let actual = render(1_000_300.);
    for x in 0..100 {
        for y in 75..100 {
            let want = reference.pixel(x, y).unwrap().alpha();
            let got = actual.pixel(x, y).unwrap().alpha();
            assert!(want.abs_diff(got) <= 16, "({x},{y}) got {got}, expected {want}");
        }
    }
}

#[test]
fn gradient_positions_use_the_complete_scrolled_box() {
    let stops = [
        GradientStop::new(0., ColorRgba::rgb(0, 0, 0)),
        GradientStop::new(1., ColorRgba::WHITE),
    ];
    let mut samples = Vec::new();
    for fill in [BackgroundFill::linear(180., stops), BackgroundFill::radial(0.5, 0., 2., stops)] {
        let gradient = BackgroundFillRes(fill);
        for (scroll, expected) in [(1_200_000., 153u8), (1_800_000., 230)] {
            let pixmap = scrolled_box(scroll, 2_000_000., |tx, node| {
                tx.edit::<Visual>(node).background_fill(Some(&gradient));
            });
            let px = pixmap.pixel(50, 50).unwrap();
            assert_eq!(px.alpha(), 255);
            assert_eq!((px.green(), px.blue()), (px.red(), px.red()));
            samples.push((px.red(), expected));
        }
    }
    // The sample lies due south of a remote center, halfway through the sweep.
    // The half-wedge start offset keeps it away from a seam.
    let conic = BackgroundFillRes(BackgroundFill::conic_deg(0.5, 0., 2.5, stops));
    let image = scrolled_box(1_800_000., 2_000_000., |tx, node| {
        tx.edit::<Visual>(node).background_fill(Some(&conic));
    });
    let px = image.pixel(50, 50).unwrap();
    assert_eq!(px.alpha(), 255);
    samples.push((px.red(), 126));
    assert!(samples.iter().all(|(got, want)| got.abs_diff(*want) <= 2), "{samples:?}");
}

#[test]
fn conic_chords_cover_the_far_corners_of_a_scrolled_box() {
    let gradient = BackgroundFillRes(BackgroundFill::conic_deg(0.5, 0., 2.5, [
        GradientStop::new(0., ColorRgba::rgb(0, 0, 0)),
        GradientStop::new(1., ColorRgba::WHITE),
    ]));
    let mut missing = Vec::new();
    for h in [10_000., 2_000_000.] {
        let image = scrolled_box(h - 100., h, |tx, node| {
            tx.edit::<Visual>(node).background_fill(Some(&gradient));
        });
        let gaps = image.pixels().iter().filter(|p| p.alpha() != 255).count();
        if gaps > 0 { missing.push((h, gaps)); }
    }
    assert!(missing.is_empty(), "(box height, uncovered pixels): {missing:?}");
}

#[test]
fn scrolled_gradient_keeps_close_stops_distinct_and_short_offsets_compact() {
    let gradient = BackgroundFillRes(BackgroundFill::linear(180., [
        GradientStop::new(0., ColorRgba::WHITE),
        GradientStop::new(0.6, ColorRgba::WHITE),
        GradientStop::new(0.60003, ColorRgba::rgb(0, 0, 0)),
        GradientStop::new(1., ColorRgba::rgb(0, 0, 0)),
    ]));
    let svg = scrolled_svg(1_200_000., 2_000_000., |tx, node| {
        tx.edit::<Visual>(node).background_fill(Some(&gradient));
    });
    let doc = Document::parse(&svg).unwrap();
    let offsets: Vec<_> = doc.descendants().filter_map(|n| n.attribute("offset")).collect();
    assert_eq!(offsets, ["0", "0.6", "0.60003", "1"]);
    let image = render_pixmap(&svg, 100, 100);
    assert!(image.pixel(50, 5).unwrap().red() > 220);
    assert!(image.pixel(50, 55).unwrap().red() < 35);
}

#[test]
fn scrolled_contours_keep_one_pixel_walls_and_five_pixel_base() {
    use nativeview_tables::shape::PolyVertex;
    let mut sides = BoxBorders::EMPTY;
    for (i, w) in [1., 1., 5., 1.].into_iter().enumerate() {
        sides.set_side_width(i, w);
        sides.set_side_color(i, Rgba::WHITE);
        sides.set_side_style(i, BorderStyle::Solid);
    }
    let mut errors = Vec::new();
    for kind in ["superellipse", "polygon", "path"] {
        let render = |h: f32| scrolled_box(h - 100., h, |tx, node| {
            let corner = CornerSpec::superellipse(20., 2.);
            let shape = BoxShapeRes(match kind {
                "polygon" => BoxShape::polygon([(0., 0.), (100., 0.), (100., h), (0., h)].map(|(x, y)| {
                    PolyVertex::new(DimCoord::px(x), DimCoord::px(y)).with_radius(20.)
                })),
                "path" => BoxShape::from_svg_path(&format!("M0 0H100V{h}H0Z")),
                _ => BoxShape::corners(corner, corner, corner, corner),
            });
            tx.edit::<Visual>(node).border_shape(Some(&shape)).box_borders(Some(&sides));
        });
        let reference = render(200.);
        for height in [600_000., 1_000_300., 2_000_000.] {
            let image = render(height);
            let mismatch = (0..100).flat_map(|x| (0..100).map(move |y| (x, y))).filter(|&(x, y)| {
                let want = if y < 70 { if x == 0 || x == 99 { 255 } else { 0 } }
                    else if (30..70).contains(&x) { if y >= 95 { 255 } else { 0 } }
                    else { reference.pixel(x, y).unwrap().alpha() };
                image.pixel(x, y).unwrap().alpha().abs_diff(want) > 16
            }).count();
            if mismatch > 0 { errors.push((kind, height, mismatch)); }
        }
    }
    assert!(errors.is_empty(), "(shape, height, mismatched pixels): {errors:?}");
}
