//! Skia rasterization tests for text antialiasing, clipping, HiDPI determinism, bitmap fallback
//! rendering, non-finite layout robustness, and `font_epoch` cache invalidation.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;

use crate::gpu::{CpuSkiaSurface, GpuSurfaceBackend};
use crate::text::{CosmicTextEngine, TextAlign};
use crate::{DisplayList, PaintOp, PixelBuffer};

fn render_text(
    engine: &Arc<CosmicTextEngine>,
    (w, h, scale): (u32, u32, f32),
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    (fg, bg): (ColorRgba, ColorRgba),
    clip: Option<LayoutRect>,
) -> PixelBuffer {
    let mut ops = Vec::with_capacity(3);
    if let Some(rect) = clip {
        ops.push(PaintOp::PushClip { rect, radius: 0.0 });
    }
    ops.push(PaintOp::DrawText {
        rect,
        text: text.to_owned(),
        font_size,
        font_weight: 400,
        text_align: TextAlign::Left,
        color: fg,
    });
    if clip.is_some() {
        ops.push(PaintOp::PopClip);
    }
    let pw = ((w as f32) * scale).ceil() as u32;
    let ph = ((h as f32) * scale).ceil() as u32;
    let mut surface = CpuSkiaSurface::with_text_engine(pw, ph, scale, Arc::clone(engine))
        .expect("cpu skia surface");
    surface
        .render_cached_with_plugins(&DisplayList { ops }, scale, bg, None)
        .expect("render text");
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn skia_text_is_antialiased_and_respects_clip() {
    let engine = CosmicTextEngine::shared();
    let bg = ColorRgba::rgb(15, 23, 42);
    let fg = ColorRgba::rgb(56, 189, 248);
    let rect = LayoutRect { x: 20.0, y: 20.0, width: 240.0, height: 48.0 };
    let buf = render_text(&engine, (320, 120, 1.0), rect, "Antialiased Orbit", 24.0, (fg, bg), None);

    let mut exact_fg_count = 0usize;
    let mut antialiased_edge_count = 0usize;
    for y in 20..68u32 {
        for x in 20..260u32 {
            let rgb = buf.get_rgb(x, y).unwrap();
            if rgb == (fg.r, fg.g, fg.b) {
                exact_fg_count += 1;
            } else if rgb != (bg.r, bg.g, bg.b) {
                let in_range = |c: u8, a: u8, b: u8| {
                    c >= a.min(b).saturating_sub(8) && c <= a.max(b).saturating_add(8)
                };
                assert!(
                    in_range(rgb.0, bg.r, fg.r)
                        && in_range(rgb.1, bg.g, fg.g)
                        && in_range(rgb.2, bg.b, fg.b),
                    "edge pixel {rgb:?} at ({x},{y}) is not a bg/fg blend"
                );
                antialiased_edge_count += 1;
            }
        }
    }
    assert!(exact_fg_count > 30, "exact_fg_count={exact_fg_count}");
    assert!(antialiased_edge_count > 30, "antialiased_edge_count={antialiased_edge_count}");

    let clip = LayoutRect { x: 30.0, y: 20.0, width: 40.0, height: 24.0 };
    let clip_buf = render_text(
        &engine,
        (200, 80, 1.0),
        clip,
        "WWWWWWWWWWWWWWWWWWWW",
        22.0,
        (fg, bg),
        Some(clip),
    );
    let mut inside_lit = 0usize;
    for y in 0..80u32 {
        for x in 0..200u32 {
            let inside = (30..70).contains(&x) && (20..44).contains(&y);
            let px = clip_buf.get_rgb(x, y);
            if inside {
                inside_lit += usize::from(px != Some((bg.r, bg.g, bg.b)));
            } else {
                assert_eq!(px, Some((bg.r, bg.g, bg.b)), "text leaked past clip at ({x},{y})");
            }
        }
    }
    assert!(inside_lit > 30, "clipped text must still paint inside the clip ({inside_lit})");
}

#[test]
fn skia_text_scales_cleanly_at_2x_hidpi_and_renders_deterministically() {
    let engine = CosmicTextEngine::shared();
    let (bg, fg) = (ColorRgba::BLACK, ColorRgba::WHITE);
    let rect = LayoutRect { x: 10.0, y: 10.0, width: 180.0, height: 40.0 };
    let buf_1x = render_text(&engine, (200, 60, 1.0), rect, "Retina 2x", 18.0, (fg, bg), None);
    let buf_2x_a = render_text(&engine, (200, 60, 2.0), rect, "Retina 2x", 18.0, (fg, bg), None);
    let buf_2x_b = render_text(&engine, (200, 60, 2.0), rect, "Retina 2x", 18.0, (fg, bg), None);
    assert_eq!(buf_2x_a.pixels(), buf_2x_b.pixels());

    let lit = |b: &PixelBuffer| b.pixels().iter().filter(|&&p| p & 0x00FF_FFFF != 0).count();
    let (lit_1x, lit_2x) = (lit(&buf_1x), lit(&buf_2x_a));
    assert!(lit_1x > 20 && lit_2x > lit_1x * 2, "lit_1x={lit_1x}, lit_2x={lit_2x}");
}

#[test]
fn skia_renders_bitmap_fallback_when_engine_has_no_system_fonts() {
    let fallback = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let rect = LayoutRect { x: 8.0, y: 8.0, width: 180.0, height: 32.0 };
    let buf = render_text(
        &fallback,
        (200, 60, 1.0),
        rect,
        "Fallback OK",
        16.0,
        (ColorRgba::WHITE, ColorRgba::BLACK),
        None,
    );
    let lit = buf.pixels().iter().filter(|&&p| p & 0x00FF_FFFF != 0).count();
    assert!(lit > 20, "fallback text must render ink ({lit})");
}

#[test]
fn skia_non_finite_text_ops_render_without_error() {
    let engine = CosmicTextEngine::shared();
    let extreme_vals = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0f32, 0.0f32, f32::MAX];
    let mut surface = CpuSkiaSurface::with_text_engine(128, 64, 1.0, Arc::clone(&engine))
        .expect("cpu skia surface");

    for &fs in &extreme_vals {
        for &w in &extreme_vals {
            let text_op = PaintOp::DrawText {
                rect: LayoutRect {
                    x: if w.is_nan() { w } else { 4.0 },
                    y: 4.0,
                    width: w,
                    height: 40.0,
                },
                text: "Edge probe 123".to_owned(),
                font_size: fs,
                font_weight: 400,
                text_align: TextAlign::Left,
                color: ColorRgba::WHITE,
            };
            surface
                .render_cached_with_plugins(
                    &DisplayList { ops: vec![text_op] },
                    1.0,
                    ColorRgba::BLACK,
                    None,
                )
                .expect("non-finite text must render without error");
        }
    }
}

#[test]
fn font_epoch_invalidates_skia_renderer_text_blob_cache() {
    let engine = Arc::new(CosmicTextEngine::new());
    if !engine.has_system_fonts() {
        return;
    }
    let renderer = crate::gpu::SkiaCanvasRenderer::with_text_engine(Arc::clone(&engine));
    let _ = renderer.build_cached_text_blob("Hello", 20.0, 400, TextAlign::Left, None, 0.0);
    let stats_before = renderer.cache_stats();
    assert!(stats_before.text_blob_entries >= 1 || stats_before.typeface_entries >= 1);

    engine.invalidate_text_scale();
    renderer.reset_cache_stats();
    let _ = renderer.build_cached_text_blob("Hello", 20.0, 400, TextAlign::Left, None, 0.0);
    let stats_after = renderer.cache_stats();
    assert_eq!(
        stats_after.text_blob_hits, 0,
        "TextBlob cache must invalidate when CosmicTextEngine::font_epoch advances: {stats_after:?}"
    );
    assert!(stats_after.text_blob_misses >= 1);
}
