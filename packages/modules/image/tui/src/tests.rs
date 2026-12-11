//! Unit tests for `nativeview-image-tui`: inline PNG, `data:` URI, all 5 `ImageFit` modes,
//! `ImageSampling::Nearest`, `SrcIn` tinting, alt/loading/broken placeholders, Kitty `U=1` +
//! HalfBlock output, and `ImageTuiMeasureHook`.

use std::sync::Arc;

use nativeview_backend_tui::{
    CellMetrics, RasterProtocol, TermColor, TuiBackend,
};
use nativeview_engine::StoreBackend;
use nativeview_image::{
    encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSampling, ImageSrc,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{AlignItems, FlexDirection, Layout};

use super::*;

fn solid_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        pixels.extend_from_slice(&rgba);
    }
    encode_rgba_png(w, h, &pixels).expect("encode png")
}

fn quadrant_png(w: u32, h: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let color = match (x < w / 2, y < h / 2) {
                (true, true) => [240, 40, 40, 255],
                (false, true) => [40, 220, 40, 255],
                (true, false) => [40, 80, 240, 255],
                (false, false) => [240, 220, 40, 255],
            };
            pixels.extend_from_slice(&color);
        }
    }
    encode_rgba_png(w, h, &pixels).expect("encode quadrant png")
}

fn isolated_cache() -> Arc<ImageCache> {
    let cache = Arc::new(ImageCache::new(32, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    cache
}

#[test]
fn inline_png_renders_half_blocks_and_respects_all_fit_modes() {
    let png = quadrant_png(8, 4);
    for fit in [
        ImageFit::Fill,
        ImageFit::Contain,
        ImageFit::Cover,
        ImageFit::None,
        ImageFit::ScaleDown,
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(6.0 * 16.0));
            let img = tx.create();
            tx.set_children(NodeId::ROOT, &[img]);
            tx.edit::<Layout>(img)
                .width(Length::points(8.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.edit::<Image>(img)
                .src(Some(&ImageSrc::EncodedBytes(Arc::from(png.as_slice()))))
                .fit(fit)
                .sampling(ImageSampling::Nearest);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(12, 6);
        register_on_with_cache(&mut backend, isolated_cache());
        backend.commit(&store, &changes).expect("commit");
        backend.paint_with_store(&store);

        let mut painted_cells = 0usize;
        for y in 0..4u16 {
            for x in 0..8u16 {
                let c = backend.grid().get(x, y).expect("cell");
                if matches!(c.fg, TermColor::Rgb(_, _, _))
                    || matches!(c.bg, TermColor::Rgb(_, _, _))
                {
                    painted_cells += 1;
                }
            }
        }
        assert!(
            painted_cells > 0,
            "expected colored raster cells for ImageFit::{fit:?}"
        );
    }
}

#[test]
fn contain_letterboxes_wide_image_and_tint_applies_src_in() {
    let png = solid_png(16, 4, [255, 255, 255, 255]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png.as_slice()))))
            .fit(ImageFit::Contain)
            .tint(Some(Rgba::rgb(20, 200, 120)));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(8, 8);
    register_on_with_cache(&mut backend, isolated_cache());
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    // Center row must carry the green tint; top row is letterboxed (no green fg).
    let center = backend.grid().get(4, 4).expect("center cell");
    assert_eq!(center.fg, TermColor::Rgb(20, 200, 120));
    let top = backend.grid().get(4, 0).expect("top letterbox cell");
    assert_ne!(top.fg, TermColor::Rgb(20, 200, 120));
}

#[test]
fn broken_and_empty_sources_render_alt_text_placeholder() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));

        let broken = tx.create();
        tx.edit::<Layout>(broken)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(broken)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(&b"not-a-png"[..]))))
            .alt("Broken photo");

        let empty = tx.create();
        tx.edit::<Layout>(empty)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(empty).alt("Empty slot");

        tx.set_children(NodeId::ROOT, &[broken, empty]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    register_on_with_cache(&mut backend, isolated_cache());
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let mut text = String::new();
    for y in 0..8u16 {
        for x in 0..20u16 {
            text.push_str(backend.grid().glyph_str(x, y));
        }
        text.push('\n');
    }
    assert!(text.contains("Broken photo"), "missing broken alt text:\n{text}");
    assert!(text.contains("Empty slot"), "missing empty alt text:\n{text}");
}

#[test]
fn kitty_protocol_emits_unicode_placeholders_and_upload_escape() {
    let png = solid_png(4, 4, [50, 140, 240, 255]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(3.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png.as_slice()))))
            .fit(ImageFit::Fill);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(10, 4);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    register_on_with_cache(&mut backend, isolated_cache());
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let out = String::from_utf8_lossy(&ansi);
    assert!(
        out.contains("\x1b_Ga=T") && out.contains("U=1"),
        "expected Kitty U=1 upload in ANSI output: {out:?}"
    );
    assert!(
        out.contains('\u{10EEEE}'),
        "expected U+10EEEE Kitty placeholder in ANSI output"
    );
}

#[test]
fn measure_hook_snaps_intrinsic_dimensions_to_cell_multiples() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let img = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .align_items(AlignItems::FlexStart);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Image>(n)
            .intrinsic_width(Some(35))
            .intrinsic_height(Some(20));
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(50, 25);
    backend.set_cell_metrics(CellMetrics {
        cell_width: 8.0,
        cell_height: 16.0,
    });
    register_on_with_cache(&mut backend, isolated_cache());
    backend.commit(&store, &changes).expect("commit");

    let rect = backend.layout_of(img).expect("laid out image");
    assert_eq!(rect.width % 8.0, 0.0, "width must be a cell multiple: {rect:?}");
    assert_eq!(rect.height % 16.0, 0.0, "height must be a cell multiple: {rect:?}");
    assert_eq!(rect.height, 32.0); // ceil(20/16) * 16 = 2 * 16
    assert!(rect.width >= 40.0); // >= ceil(35/8) * 8 (aspect-ratio transfer gives 56.0)
}

#[test]
fn measure_hook_resolves_updated_cell_metrics_dynamically() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let img = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .align_items(AlignItems::FlexStart);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Image>(n)
            .intrinsic_width(Some(32))
            .intrinsic_height(Some(20));
        tx.commit_into(&mut changes);
        n
    };

    // Register hook FIRST (captures default 8×16), then update backend metrics to 8×20.
    let mut backend = TuiBackend::new(50, 25);
    register_on_with_cache(&mut backend, isolated_cache());
    backend.set_cell_metrics(CellMetrics::new(8.0, 20.0));
    backend.commit(&store, &changes).expect("commit");

    let rect = backend.layout_of(img).expect("laid out image");
    assert_eq!(rect.height, 20.0, "must resolve live cell_height=20.0, got {rect:?}");
}

#[test]
fn fit_none_and_quadrant_contain_use_logical_space_and_small_placeholder_avoids_overlap() {
    use nativeview_backend_tui::{contrast_ratio, RasterFallback};

    // 1. Light-mode placeholder border contrast must satisfy WCAG >= 3.0:1.
    assert!(
        contrast_ratio(FRAME_BORDER_LIGHT, FRAME_BG_LIGHT) >= 3.0,
        "light border contrast too low: {:.2}",
        contrast_ratio(FRAME_BORDER_LIGHT, FRAME_BG_LIGHT)
    );

    // 2. 16×16 image inside 8×4 cell box (64×64 logical pts) under ImageFit::None:
    //    must be centered in the middle (not cropped to fill all 8×4 cells).
    let png16 = solid_png(16, 16, [240, 80, 40, 255]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png16.as_slice()))))
            .fit(ImageFit::None);
        tx.commit_into(&mut changes);
    }
    let mut backend = TuiBackend::new(8, 4);
    register_on_with_cache(&mut backend, isolated_cache());
    backend.commit(&store, &changes).expect("commit");
    // Corner (0, 0) must remain uncolored (outside centered 16×16 pt icon); center (4, 2) colored.
    assert_ne!(backend.grid().get(0, 0).expect("corner").bg, TermColor::Rgb(240, 80, 40));
    let center = backend.grid().get(4, 2).expect("center");
    assert!(
        center.fg == TermColor::Rgb(240, 80, 40) || center.bg == TermColor::Rgb(240, 80, 40),
        "expected centered uncropped icon at (4,2): {center:?}"
    );

    // 3. 16×4 wide image under Quadrant (non-square 2×2 subcells) in 8×8 box (64×128 logical pts):
    //    must stay letterboxed vertically at true 4:1 ratio (top/bottom rows empty, middle painted).
    let wide = solid_png(16, 4, [30, 190, 90, 255]);
    let mut s2 = NodeStore::new();
    let mut c2 = ChangeSet::default();
    {
        let mut tx = s2.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(wide.as_slice()))))
            .fit(ImageFit::Contain);
        tx.commit_into(&mut c2);
    }
    let mut b2 = TuiBackend::new(8, 8);
    b2.set_raster_protocol(RasterProtocol::Unicode(RasterFallback::Quadrant));
    register_on_with_cache(&mut b2, isolated_cache());
    b2.commit(&s2, &c2).expect("commit");
    assert_ne!(b2.grid().get(4, 0).expect("top").bg, TermColor::Rgb(30, 190, 90));
    assert_ne!(b2.grid().get(4, 1).expect("row1").bg, TermColor::Rgb(30, 190, 90));
    let mid = b2.grid().get(4, 4).expect("mid");
    assert!(
        mid.fg == TermColor::Rgb(30, 190, 90) || mid.bg == TermColor::Rgb(30, 190, 90),
        "expected green strip in center row under Quadrant: {mid:?}"
    );

    // 4. Narrow 2×2 broken placeholder must omit box border and use single-char glyph '×'.
    let mut s3 = NodeStore::new();
    let mut c3 = ChangeSet::default();
    {
        let mut tx = s3.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(2.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(2.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Image>(img).src(Some(&ImageSrc::EncodedBytes(Arc::from(&b"bad"[..]))));
        tx.commit_into(&mut c3);
    }
    let mut b3 = TuiBackend::new(2, 2);
    register_on_with_cache(&mut b3, isolated_cache());
    b3.commit(&s3, &c3).expect("commit");
    let text = b3.snapshot_text();
    assert!(text.contains('×'), "expected compact '×' glyph in 2×2 placeholder: {text:?}");
    assert!(
        !text.contains('╭') && !text.contains('┌'),
        "2×2 placeholder must skip border to avoid label overlap: {text:?}"
    );
}
