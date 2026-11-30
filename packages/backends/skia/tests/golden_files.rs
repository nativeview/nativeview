//! Skia renders against the shared `nve-golden` harness: the checked-in reference
//! (`tests/goldens/*.png`, `assert_golden!`, blessed locally via `NVE_UPDATE_GOLDENS=1`), render
//! determinism, layout-driven masks, and `PixelBuffer` <-> straight-alpha RGBA conversion.
//!
//! The checked-in scene is deliberately anti-aliasing free: every edge is integer-aligned at
//! scale 1 and nothing is rounded, rotated, or text, so no pixel has fractional coverage. That
//! removes the platform-dependent part of Skia's CPU raster (edge coverage), leaving solid fills
//! and src-over blends whose rounding stays within `cross_os_perceptual`'s per-channel tolerance
//! (2). The reference therefore keeps the preset's zero mismatch budget on every OS instead of an
//! invented per-OS pixel budget; AA-heavy content is covered by the in-process CPU/GPU parity
//! tests, which compare two renders on the same machine.

use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::image_cache::{decode_png as skia_decode_png, encode_rgba_png};
use nve_backend_skia::text::CosmicTextEngine;
use nve_backend_skia::{PixelBuffer, SkiaBackend};
use nve_engine::{StoreBackend, Viewport};
use nve_golden::{GoldenDiffConfig, MaskRegion, RgbaImage, assert_golden, diff_rgba, encode_png};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{Layout, TextContent, Visual};

#[path = "support/golden.rs"]
mod golden_support;
use golden_support::rgba;

const W: u32 = 120;
const H: u32 = 64;

/// Integer-aligned card with an integer border and a translucent badge (no rounded corners, no
/// text): bordered fills plus a src-over blend, with zero anti-aliased pixels.
fn render_card(card_color: Rgba) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(96.0))
            .height(Length::points(40.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0));
        tx.edit::<Visual>(card)
            .background(card_color)
            .border_color(Rgba::rgb(226, 232, 240))
            .border_width(2.0);
        let badge = tx.create();
        tx.edit::<Layout>(badge)
            .width(Length::points(32.0))
            .height(Length::points(16.0))
            .margin_left(Length::points(8.0))
            .margin_top(Length::points(8.0));
        tx.edit::<Visual>(badge)
            .background(Rgba::new(250, 204, 21, 160));
        tx.set_children(card, &[badge]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nve_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W as f32,
            height: H as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let mut fb = PixelBuffer::new_transparent_rgba(W, H);
    backend.rasterize(&mut fb, ColorRgba::TRANSPARENT);
    fb
}

#[test]
fn bordered_card_matches_checked_in_reference() {
    let render = render_card(Rgba::rgb(37, 99, 235));
    // AA-free by construction: only root, border, card and the blended badge colors exist.
    let bytes = render.to_rgba8();
    let mut colors: Vec<[u8; 4]> = bytes.as_chunks::<4>().0.to_vec();
    colors.sort_unstable();
    colors.dedup();
    assert_eq!(colors.len(), 4, "anti-aliased pixels crept in: {colors:?}");
    assert_golden!("bordered_card_120x64", rgba(&render).view(), GoldenDiffConfig::cross_os_perceptual());
}

#[test]
fn text_render_is_deterministic_without_system_fonts() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(120.0)).height(Length::points(64.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(15, 23, 42));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(96.0))
            .height(Length::points(40.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(37, 99, 235)).border_radius(8.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Golden");
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    let engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let render = |engine: Arc<CosmicTextEngine>| {
        let mut backend = SkiaBackend::with_layout_and_text_engine(nve_layout::TaffyStoreLayout::new(), engine);
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 120.0, height: 64.0, scale_factor: 1.0 });
        backend.commit(&store, &changes).expect("commit");
        let mut fb = PixelBuffer::new_transparent_rgba(120, 64);
        backend.rasterize(&mut fb, ColorRgba::TRANSPARENT);
        rgba(&fb)
    };
    let (a, b) = (render(Arc::clone(&engine)), render(engine));
    let report = diff_rgba(a.view(), b.view(), &GoldenDiffConfig::strict(), None).expect("diff");
    assert!(report.passed, "deterministic render must match strictly: {report:?}");
}

#[test]
fn masks_from_live_visual_rects_cover_the_scaled_node() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let clock = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(100.0)).height(Length::points(60.0));
        let clock = tx.create();
        tx.edit::<Layout>(clock)
            .width(Length::points(20.0))
            .height(Length::points(10.0))
            .margin_left(Length::points(10.0))
            .margin_top(Length::points(5.0));
        tx.edit::<Visual>(clock).background(Rgba::rgb(255, 0, 0));
        tx.set_children(NodeId::ROOT, &[clock]);
        tx.commit_into(&mut changes);
        clock
    };
    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 100.0, height: 60.0, scale_factor: 2.0 });
    backend.commit(&store, &changes).expect("commit");
    let r = backend.visual_rect_of(&store, clock).expect("clock rect");
    let mask = MaskRegion::from_logical(r.x, r.y, r.width, r.height, backend.viewport().scale_factor, 1);
    assert_eq!(mask, MaskRegion::new(19, 9, 42, 22));
}

#[test]
fn pixel_buffer_rgba_conversion_round_trips_and_the_image_decoder_reads_golden_pngs() {
    let src = [
        255, 0, 0, 0, // transparent red
        0, 255, 0, 128, // semi-transparent green
        0, 0, 255, 255, // opaque blue
        12, 34, 56, 200, // translucent dark
    ];
    let mut alpha_buf = PixelBuffer::new_transparent_rgba(2, 2);
    alpha_buf.write_unpremul_rgba8(2, 2, &src);
    assert!(alpha_buf.has_alpha());
    assert_eq!(alpha_buf.alpha(), Some(&[0, 128, 255, 200][..]));
    assert_eq!((alpha_buf.get_rgb(0, 0), alpha_buf.get_alpha(1, 1)), (Some((255, 0, 0)), Some(200)));
    assert_eq!(alpha_buf.to_rgba8(), src);
    alpha_buf.alpha_mut().expect("mutable alpha")[0] = 64;
    assert_eq!(alpha_buf.get_alpha(0, 0), Some(64));

    let mut opaque = PixelBuffer::new(2, 2);
    opaque.write_unpremul_rgba8(2, 2, &src);
    assert!(!opaque.has_alpha() && opaque.alpha().is_none() && opaque.alpha_mut().is_none());
    assert_eq!(opaque.get_alpha(0, 0), Some(255));
    assert_eq!(&opaque.to_rgba8()[12..], &[12, 34, 56, 255], "no alpha plane reads as opaque");
    assert_eq!(PixelBuffer::from_rgba8(2, 2, &src).expect("from").to_rgba8(), src);
    assert!(PixelBuffer::from_rgba8(2, 2, &src[..15]).is_none());

    // The production decoder reads harness-written PNGs losslessly; its encoder rejects bad input.
    let png = encode_png(RgbaImage::from_rgba(2, 2, src.to_vec()).expect("image").view()).expect("encode");
    let decoded = skia_decode_png(&png).expect("decode");
    assert_eq!((decoded.width(), decoded.height(), decoded.rgba()), (2, 2, &src[..]));
    assert!(encode_rgba_png(4, 4, &[0u8; 10]).is_err());
    assert!(encode_rgba_png(0, 4, &[]).is_err());
}
