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
use nativeview_tables::shape::{BoxShape, BoxShapeRes, DimCoord, ShapeCmd};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, Display, FlexDirection, Layout,
    Overflow, TextAlign, TextContent, TextDecoration, Transform, Typography, Visual,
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

#[test]
fn parity_text_and_rich_paragraph_matches_skia() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(360.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(12.0))
            .padding_left(Length::points(18.0))
            .padding_top(Length::points(18.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(14, 16, 22));

        let mut h1 = tx.spawn();
        h1.edit::<Layout>()
            .width(Length::points(324.0))
            .height(Length::points(30.0));
        h1.edit::<TextContent>().text("Pro camera capture.");
        h1.edit::<Typography>()
            .font_size(22.0)
            .font_weight(700)
            .color(Rgba::rgb(245, 247, 252));
        let h1_id = h1.id();

        let mut centered = tx.spawn();
        centered
            .edit::<Layout>()
            .width(Length::points(324.0))
            .height(Length::points(22.0));
        centered.edit::<TextContent>().text("One Rust API · 4K 60fps");
        centered
            .edit::<Typography>()
            .font_size(14.0)
            .font_weight(500)
            .text_align(TextAlign::Center)
            .color(Rgba::rgb(172, 182, 200));
        let centered_id = centered.id();

        let mut para = tx.spawn();
        para.edit::<Layout>()
            .width(Length::points(324.0))
            .height(Length::points(44.0));
        para.edit::<Typography>()
            .font_size(14.0)
            .font_weight(400)
            .color(Rgba::rgb(220, 226, 238));
        let para_id = para.id();

        let mut s1 = tx.spawn();
        s1.edit::<Layout>().display(Display::Inline);
        s1.edit::<TextContent>().text("Run ");
        let s1_id = s1.id();

        let mut s2 = tx.spawn();
        s2.edit::<Layout>().display(Display::Inline);
        s2.edit::<TextContent>().text("camera.capture()");
        s2.edit::<Visual>()
            .background(Rgba::new(255, 255, 255, 28));
        s2.edit::<Typography>()
            .font_family(Some(&nativeview_store::TextRes::from("ui-monospace, monospace")))
            .font_weight(600)
            .color(Rgba::rgb(251, 191, 36));
        let s2_id = s2.id();

        let mut s3 = tx.spawn();
        s3.edit::<Layout>().display(Display::Inline);
        s3.edit::<TextContent>().text(" directly");
        s3.edit::<Typography>()
            .text_decoration(TextDecoration::UNDERLINE)
            .color(Rgba::rgb(147, 197, 253));
        let s3_id = s3.id();

        tx.set_children(para_id, &[s1_id, s2_id, s3_id]);
        tx.set_children(NodeId::ROOT, &[h1_id, centered_id, para_id]);
        tx.commit_into(&mut changes);
    }

    let w = 360u32;
    let h = 180u32;
    let clear = ColorRgba::rgb(14, 16, 22);
    let engine = nativeview_export_fonts::bundled_export_text_engine();

    let mut svg_backend = SvgBackend::with_text_engine(Arc::clone(&engine));
    svg_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    svg_backend.commit(&store, &changes).expect("svg commit");
    let svg = svg_backend.export_svg_with_options(&store, SvgExportOptions::with_clear_color(clear));
    assert!(!svg.contains("<text"), "exported SVG must not contain <text>");

    let mut skia = SkiaBackend::with_text_engine(engine);
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    skia.commit(&store, &changes).expect("skia commit");
    let mut buf = PixelBuffer::new(w, h);
    skia.rasterize_with_store(&store, &mut buf, clear);
    let mut skia_rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in buf.pixels() {
        skia_rgba.push(((px >> 16) & 0xff) as u8);
        skia_rgba.push(((px >> 8) & 0xff) as u8);
        skia_rgba.push((px & 0xff) as u8);
        skia_rgba.push(255);
    }

    let svg_rgba = rasterize_svg_rgba(&svg, w, h);
    let cfg = GoldenDiffConfig::cross_os_perceptual()
        .with_max_channel_delta(10)
        .with_max_mismatch_ratio(0.02);
    let report = diff_rgba(
        RgbaView::tight(w, h, &skia_rgba).expect("skia view"),
        RgbaView::tight(w, h, &svg_rgba).expect("svg view"),
        &cfg,
        None,
    )
    .expect("diff_rgba");
    assert!(
        report.passed,
        "SVG vs Skia text parity failed: mismatched={} ({:.3}%), max_delta={}, max_yiq={:.3}",
        report.mismatched_pixels,
        report.mismatch_ratio * 100.0,
        report.max_channel_delta_seen,
        report.max_yiq_delta_seen
    );
}

#[test]
fn parity_translucent_box_shape_outer_shadow_and_path_outline() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(140.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(28.0))
            .padding_left(Length::points(24.0))
            .padding_top(Length::points(24.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(240, 242, 248));

        // 1. Translucent circle `BoxShape` with dark outer shadow — interior must be cut out
        //    matching Skia's `ClipOp::Difference` (no shadow bleeding inside the circle).
        let circle = BoxShapeRes(BoxShape::circle(44.0, 44.0, 38.0));
        let outer_shadow = BoxShadows(Arc::from([BoxShadow::new(
            4.0,
            6.0,
            10.0,
            Rgba::new(0, 0, 0, 180),
        )]));
        let mut c1 = tx.spawn();
        c1.edit::<Layout>()
            .width(Length::points(88.0))
            .height(Length::points(88.0));
        c1.edit::<Visual>()
            .background(Rgba::new(59, 130, 246, 80))
            .border_shape(Some(&circle))
            .box_shadows(Some(&outer_shadow));
        let id1 = c1.id();

        // 2. `BoxShape::Path` diamond with an outset CSS `outline` (`inset_px = -width`) — must
        //    render visibly instead of self-canceling via identical even-odd contours.
        let diamond = BoxShapeRes(BoxShape::Path(Arc::from([
            ShapeCmd::MoveTo(DimCoord::pct(0.5), DimCoord::px(8.0)),
            ShapeCmd::LineTo(DimCoord::new(1.0, -8.0), DimCoord::pct(0.5)),
            ShapeCmd::LineTo(DimCoord::pct(0.5), DimCoord::new(1.0, -8.0)),
            ShapeCmd::LineTo(DimCoord::px(8.0), DimCoord::pct(0.5)),
            ShapeCmd::Close,
        ])));
        let mut c2 = tx.spawn();
        c2.edit::<Layout>()
            .width(Length::points(88.0))
            .height(Length::points(88.0));
        c2.edit::<Visual>()
            .background(Rgba::rgb(16, 185, 129))
            .border_shape(Some(&diamond))
            .outline_width(3.0)
            .outline_color(Rgba::rgb(17, 24, 39));
        let id2 = c2.id();

        tx.set_children(NodeId::ROOT, &[id1, id2]);
        tx.commit_into(&mut changes);
    }
    assert_svg_matches_skia(
        "translucent_box_shape_outer_shadow_and_path_outline",
        &store,
        &changes,
        300,
        140,
        ColorRgba::rgb(240, 242, 248),
        0.025,
    );
}

#[test]
fn parity_small_glow_shadow_and_rotated_scaled_transform() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(260.0))
            .height(Length::points(140.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(60.0))
            .padding_left(Length::points(56.0))
            .padding_top(Length::points(56.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 14, 20));

        // Small 8x8 glowing dot with large 24px blur radius (sigma = 12, pad = 46 > 4 * 8):
        // filter region must switch to exact `userSpaceOnUse` instead of clipping at 4x bbox.
        let glow = BoxShadows(Arc::from([BoxShadow::new(
            0.0,
            0.0,
            24.0,
            Rgba::new(255, 165, 32, 230),
        )]));
        let mut dot = tx.spawn();
        dot.edit::<Layout>()
            .width(Length::points(8.0))
            .height(Length::points(8.0));
        dot.edit::<Visual>()
            .background(Rgba::rgb(255, 200, 80))
            .border_radius(4.0)
            .box_shadows(Some(&glow));
        let dot_id = dot.id();

        // Rotated + non-uniformly scaled card verifying high-precision `matrix(a b c d tx ty)`.
        let mut card = tx.spawn();
        card.edit::<Layout>()
            .width(Length::points(64.0))
            .height(Length::points(36.0));
        card.edit::<Visual>()
            .background(Rgba::rgb(99, 102, 241))
            .border_radius(8.0);
        card.edit::<Transform>()
            .rotate_deg(15.0)
            .scale_x(1.15)
            .scale_y(0.9);
        let card_id = card.id();

        tx.set_children(NodeId::ROOT, &[dot_id, card_id]);
        tx.commit_into(&mut changes);
    }
    assert_svg_matches_skia(
        "small_glow_shadow_and_rotated_scaled_transform",
        &store,
        &changes,
        260,
        140,
        ColorRgba::rgb(12, 14, 20),
        0.02,
    );
}

#[test]
fn parity_tight_box_text_descender_clipping() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(220.0))
            .height(Length::points(90.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(12.0))
            .padding_left(Length::points(16.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(14, 16, 22));

        // Tight height where baseline fits inside rect.height but descenders (`gjpqy`) extend past.
        let mut tight = tx.spawn();
        tight
            .edit::<Layout>()
            .width(Length::points(140.0))
            .height(Length::points(19.0));
        tight.edit::<TextContent>().text("gjpqy WWWWW");
        tight
            .edit::<Typography>()
            .font_size(20.0)
            .font_weight(600)
            .color(Rgba::rgb(245, 247, 252));
        let tight_id = tight.id();

        tx.set_children(NodeId::ROOT, &[tight_id]);
        tx.commit_into(&mut changes);
    }
    let w = 220u32;
    let h = 90u32;
    let clear = ColorRgba::rgb(14, 16, 22);
    let engine = nativeview_export_fonts::bundled_export_text_engine();

    let mut svg_backend = SvgBackend::with_text_engine(Arc::clone(&engine));
    svg_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    svg_backend.commit(&store, &changes).expect("svg commit");
    let svg = svg_backend.export_svg_with_options(&store, SvgExportOptions::with_clear_color(clear));
    assert!(
        svg.contains("<clipPath"),
        "tight text box with overflowing descenders must emit a clipPath: {svg}"
    );

    let mut skia = SkiaBackend::with_text_engine(engine);
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    skia.commit(&store, &changes).expect("skia commit");
    let mut buf = PixelBuffer::new(w, h);
    skia.rasterize_with_store(&store, &mut buf, clear);
    let mut skia_rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in buf.pixels() {
        skia_rgba.push(((px >> 16) & 0xff) as u8);
        skia_rgba.push(((px >> 8) & 0xff) as u8);
        skia_rgba.push((px & 0xff) as u8);
        skia_rgba.push(255);
    }

    let svg_rgba = rasterize_svg_rgba(&svg, w, h);
    let cfg = GoldenDiffConfig::cross_os_perceptual()
        .with_max_channel_delta(10)
        .with_max_mismatch_ratio(0.02);
    let report = diff_rgba(
        RgbaView::tight(w, h, &skia_rgba).expect("skia view"),
        RgbaView::tight(w, h, &svg_rgba).expect("svg view"),
        &cfg,
        None,
    )
    .expect("diff_rgba");
    assert!(
        report.passed,
        "SVG vs Skia tight-box text clipping failed: mismatched={} ({:.3}%), max_delta={}, max_yiq={:.3}",
        report.mismatched_pixels,
        report.mismatch_ratio * 100.0,
        report.max_channel_delta_seen,
        report.max_yiq_delta_seen
    );
}
