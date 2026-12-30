//! Shared SVG vs Skia rasterization and pixel-diff helpers for `skia_parity*.rs`.

#![cfg(not(target_arch = "wasm32"))]
#![allow(dead_code)]

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{diff_rgba, GoldenDiffConfig, RgbaView};
use nativeview_store::{ChangeSet, NodeStore};

pub(crate) fn rasterize_svg_rgba(svg: &str, w: u32, h: u32) -> Vec<u8> {
    rasterize_svg_transformed(svg, w, h, tiny_skia::Transform::identity())
}

pub(crate) fn rasterize_svg_transformed(svg: &str, w: u32, h: u32, transform: tiny_skia::Transform) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_str(
        svg,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .expect("parse SVG");
    let mut pixmap = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // Unpremultiply tiny-skia RGBA8 to straight RGBA8 for `nativeview_golden::diff_rgba`.
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in pixmap.pixels() {
        let c = px.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    rgba
}

pub(crate) fn rasterize_skia_rgba(
    store: &NodeStore,
    changes: &ChangeSet,
    w: u32,
    h: u32,
    clear: ColorRgba,
) -> Vec<u8> {
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 },
    );
    skia.commit(store, changes).expect("skia commit");
    let mut buf = PixelBuffer::new(w, h);
    skia.rasterize_with_store(store, &mut buf, clear);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in buf.pixels() {
        rgba.extend_from_slice(&[
            ((px >> 16) & 0xff) as u8,
            ((px >> 8) & 0xff) as u8,
            (px & 0xff) as u8,
            255,
        ]);
    }
    rgba
}

pub(crate) fn assert_svg_matches_skia(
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
        Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 },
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
