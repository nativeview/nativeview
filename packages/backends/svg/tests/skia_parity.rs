//! Pixel-diff parity tests comparing `SvgBackend` (rasterized with `resvg`) directly against
//! `SkiaBackend` over identical `NodeStore` scenes.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{diff_rgba, GoldenDiffConfig, RgbaView};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, FlexDirection, Layout, Overflow,
    Transform, Visual,
};

fn rasterize_svg_rgba(svg: &str, w: u32, h: u32) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_str(
        svg,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .expect("parse SVG");
    let mut pixmap = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    // Unpremultiply tiny-skia RGBA8 to straight RGBA8 for `nativeview_golden::diff_rgba`.
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in pixmap.pixels() {
        let c = px.demultiply();
        rgba.push(c.red());
        rgba.push(c.green());
        rgba.push(c.blue());
        rgba.push(c.alpha());
    }
    rgba
}

fn rasterize_skia_rgba(
    store: &NodeStore,
    changes: &ChangeSet,
    w: u32,
    h: u32,
    clear: ColorRgba,
) -> Vec<u8> {
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    skia.commit(store, changes).expect("skia commit");
    let mut buf = PixelBuffer::new(w, h);
    skia.rasterize_with_store(store, &mut buf, clear);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in buf.pixels() {
        rgba.push(((px >> 16) & 0xff) as u8);
        rgba.push(((px >> 8) & 0xff) as u8);
        rgba.push((px & 0xff) as u8);
        rgba.push(255);
    }
    rgba
}

fn assert_svg_matches_skia(
    name: &str,
    store: &NodeStore,
    changes: &ChangeSet,
    w: u32,
    h: u32,
    clear: ColorRgba,
    max_diff_ratio: f32,
) {
    let mut svg_backend = SvgBackend::new();
    svg_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    svg_backend.commit(store, changes).expect("svg commit");
    let svg = svg_backend.export_svg_with_options(store, SvgExportOptions::with_clear_color(clear));

    let svg_rgba = rasterize_svg_rgba(&svg, w, h);
    let skia_rgba = rasterize_skia_rgba(store, changes, w, h, clear);

    let cfg = GoldenDiffConfig::cross_os_perceptual()
        .with_max_channel_delta(6)
        .with_max_mismatch_ratio(max_diff_ratio);
    let report = diff_rgba(
        RgbaView::tight(w, h, &skia_rgba).expect("skia view"),
        RgbaView::tight(w, h, &svg_rgba).expect("svg view"),
        &cfg,
        None,
    )
    .expect("diff_rgba");
    assert!(
        report.passed,
        "SVG vs Skia parity failed for '{name}': mismatched={} ({:.3}%), max_delta={}, max_yiq={:.3}",
        report.mismatched_pixels,
        report.mismatch_ratio * 100.0,
        report.max_channel_delta_seen,
        report.max_yiq_delta_seen
    );
}

#[test]
fn parity_squircle_cards_gradients_and_borders() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(12.0))
            .padding_left(Length::points(16.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 12, 16));

        let linear_135 = BackgroundFillRes(BackgroundFill::linear(
            135.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(52, 58, 76)),
                GradientStop::new(0.5, ColorRgba::rgb(28, 32, 44)),
                GradientStop::new(1.0, ColorRgba::rgb(16, 18, 26)),
            ],
        ));
        let radial = BackgroundFillRes(BackgroundFill::radial(
            0.5,
            0.46,
            0.95,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(78, 52, 24)),
                GradientStop::new(0.55, ColorRgba::rgb(42, 30, 18)),
                GradientStop::new(1.0, ColorRgba::rgb(16, 16, 20)),
            ],
        ));

        let mut c1 = tx.spawn();
        c1.edit::<Layout>()
            .width(Length::points(138.0))
            .height(Length::points(148.0));
        c1.edit::<Visual>()
            .background_fill(Some(&linear_135))
            .border_radius(24.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.5)
            .border_color(Rgba::new(255, 255, 255, 50));
        let id1 = c1.id();

        let mut c2 = tx.spawn();
        c2.edit::<Layout>()
            .width(Length::points(138.0))
            .height(Length::points(148.0));
        c2.edit::<Visual>()
            .background_fill(Some(&radial))
            .border_radius(24.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.0)
            .border_color(Rgba::new(255, 190, 110, 64));
        let id2 = c2.id();

        tx.set_children(NodeId::ROOT, &[id1, id2]);
        tx.commit_into(&mut changes);
    }
    assert_svg_matches_skia(
        "squircle_cards_gradients_and_borders",
        &store,
        &changes,
        320,
        180,
        ColorRgba::rgb(12, 12, 16),
        0.015,
    );
}

#[test]
fn parity_outer_and_inset_box_shadows() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(24.0))
            .padding_left(Length::points(24.0))
            .padding_top(Length::points(24.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(242, 242, 246));

        let outer = BoxShadows(Arc::from([BoxShadow::new(
            0.0,
            8.0,
            18.0,
            Rgba::new(0, 0, 0, 90),
        )]));
        let inset = BoxShadows(Arc::from([
            BoxShadow::new(0.0, 10.0, 22.0, Rgba::new(0, 0, 0, 36))
                .spread(-10.0)
                .inset(),
            BoxShadow::new(0.0, -4.0, 12.0, Rgba::new(255, 255, 255, 220))
                .spread(-4.0)
                .inset(),
        ]));

        let mut c1 = tx.spawn();
        c1.edit::<Layout>()
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        c1.edit::<Visual>()
            .background(Rgba::rgb(255, 255, 255))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .box_shadows(Some(&outer));
        let id1 = c1.id();

        let mut c2 = tx.spawn();
        c2.edit::<Layout>()
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        c2.edit::<Visual>()
            .background(Rgba::rgb(238, 238, 242))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.0)
            .border_color(Rgba::new(0, 0, 0, 18))
            .box_shadows(Some(&inset));
        let id2 = c2.id();

        tx.set_children(NodeId::ROOT, &[id1, id2]);
        tx.commit_into(&mut changes);
    }
    assert_svg_matches_skia(
        "outer_and_inset_box_shadows",
        &store,
        &changes,
        320,
        180,
        ColorRgba::rgb(242, 242, 246),
        0.02,
    );
}

#[test]
fn parity_clips_opacity_transforms_box_shape_and_filters() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(140.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(18, 22, 30));

        let shape = BoxShapeRes(BoxShape::circle(45.0, 45.0, 40.0));
        let filter = FilterListRes(FilterList::from_slice(&[Filter::Blur(2.0)]));

        let mut clip_box = tx.spawn();
        clip_box
            .edit::<Layout>()
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        clip_box
            .edit::<Visual>()
            .background(Rgba::rgb(30, 40, 56))
            .border_radius(16.0)
            .corner_curve(CornerCurve::Continuous)
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip);
        clip_box.edit::<Transform>().translate_x(16.0).translate_y(24.0);
        let clip_id = clip_box.id();

        let mut inner = tx.spawn();
        inner
            .edit::<Layout>()
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        inner
            .edit::<Visual>()
            .background(Rgba::rgb(245, 158, 11))
            .opacity(0.8);
        let inner_id = inner.id();
        tx.set_children(clip_id, &[inner_id]);

        let mut shaped = tx.spawn();
        shaped
            .edit::<Layout>()
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        shaped
            .edit::<Visual>()
            .background(Rgba::rgb(59, 130, 246))
            .border_shape(Some(&shape))
            .filter(Some(&filter));
        shaped
            .edit::<Transform>()
            .translate_x(40.0)
            .translate_y(20.0);
        let shaped_id = shaped.id();

        tx.set_children(NodeId::ROOT, &[clip_id, shaped_id]);
        tx.commit_into(&mut changes);
    }
    assert_svg_matches_skia(
        "clips_opacity_transforms_box_shape_and_filters",
        &store,
        &changes,
        240,
        140,
        ColorRgba::rgb(18, 22, 30),
        0.025,
    );
}
