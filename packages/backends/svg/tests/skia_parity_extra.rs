//! Additional SVG vs Skia pixel-diff parity tests split from `skia_parity.rs` to stay `< 650` lines.

#![cfg(not(target_arch = "wasm32"))]

mod parity_support;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{diff_rgba, GoldenDiffConfig, RgbaView};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    BoxShadow, BoxShadows, FlexDirection, Layout, TextContent, Transform, Typography, Visual,
};
use parity_support::{assert_svg_matches_skia, rasterize_svg_rgba};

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
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(12, 14, 20));
        let glow = BoxShadows(Arc::from([BoxShadow::new(0.0, 0.0, 24.0, Rgba::new(255, 165, 32, 230))]));
        let mut dot = tx.spawn();
        dot.edit::<Layout>().width(Length::points(8.0)).height(Length::points(8.0));
        dot.edit::<Visual>().background(Rgba::rgb(255, 200, 80)).border_radius(4.0).box_shadows(Some(&glow));
        let dot_id = dot.id();
        let mut card = tx.spawn();
        card.edit::<Layout>().width(Length::points(64.0)).height(Length::points(36.0));
        card.edit::<Visual>().background(Rgba::rgb(99, 102, 241)).border_radius(8.0);
        card.edit::<Transform>().rotate_deg(15.0).scale_x(1.15).scale_y(0.9);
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
            .width(Length::points(220.0)).height(Length::points(90.0))
            .flex_direction(FlexDirection::Column).row_gap(Length::points(12.0))
            .padding_left(Length::points(16.0)).padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(14, 16, 22));
        let mut tight = tx.spawn();
        tight.edit::<Layout>().width(Length::points(140.0)).height(Length::points(19.0));
        tight.edit::<TextContent>().text("gjpqy WWWWW");
        tight.edit::<Typography>().font_size(20.0).font_weight(600).color(Rgba::rgb(245, 247, 252));
        let tight_id = tight.id();
        tx.set_children(NodeId::ROOT, &[tight_id]);
        tx.commit_into(&mut changes);
    }
    let (w, h, clear) = (220u32, 90u32, ColorRgba::rgb(14, 16, 22));
    let engine = nativeview_export_fonts::bundled_export_text_engine();
    let mut svg_b = SvgBackend::with_text_engine(Arc::clone(&engine));
    svg_b.set_viewport(SurfaceId::ROOT, Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 });
    svg_b.commit(&store, &changes).expect("svg commit");
    let svg = svg_b.export_svg_with_options(&store, SvgExportOptions::with_clear_color(clear));
    assert!(svg.contains("<clipPath"), "tight text box with overflowing descenders must emit clipPath");
    let mut skia = SkiaBackend::with_text_engine(engine);
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 });
    skia.commit(&store, &changes).expect("skia commit");
    let mut buf = PixelBuffer::new(w, h);
    skia.rasterize_with_store(&store, &mut buf, clear);
    let mut skia_rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in buf.pixels() {
        skia_rgba.extend_from_slice(&[((px >> 16) & 0xff) as u8, ((px >> 8) & 0xff) as u8, (px & 0xff) as u8, 255]);
    }
    let svg_rgba = rasterize_svg_rgba(&svg, w, h);
    let cfg = GoldenDiffConfig::cross_os_perceptual().with_max_channel_delta(10).with_max_mismatch_ratio(0.02);
    let report = diff_rgba(
        RgbaView::tight(w, h, &skia_rgba).expect("skia view"),
        RgbaView::tight(w, h, &svg_rgba).expect("svg view"),
        &cfg,
        None,
    ).expect("diff_rgba");
    assert!(report.passed, "SVG vs Skia tight-box text clipping failed: mismatched={}", report.mismatched_pixels);
}
