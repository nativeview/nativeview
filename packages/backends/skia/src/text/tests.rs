use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;

use std::sync::Arc;

use crate::font::BitmapFontTextMeasurer;
use crate::gpu::{CpuSkiaSurface, GpuSurfaceBackend};
use crate::text::{parse_font_weight, CosmicTextEngine, TextAlign};
use crate::{DisplayList, PaintOp, PixelBuffer};

#[test]
fn cosmic_engine_discovers_system_fonts_and_measures_proportionally() {
    let engine = CosmicTextEngine::shared();
    assert!(
        engine.has_system_fonts(),
        "expected native system fonts to be discovered on host"
    );
    assert!(engine.loaded_font_count() > 0);

    assert_eq!(engine.measure_text("", 16.0, None), (0.0, 0.0));

    let (w_narrow, h_narrow) = engine.measure_text("iiii", 20.0, None);
    let (w_wide, h_wide) = engine.measure_text("WWWW", 20.0, None);
    assert!(
        w_narrow > 0.0 && w_wide > w_narrow * 1.8,
        "expected proportional shaping ('iiii'={w_narrow} vs 'WWWW'={w_wide})"
    );
    assert_eq!(h_narrow, h_wide);

    let (w_small, h_small) = engine.measure_text("Native View Engine", 12.0, None);
    let (w_large, h_large) = engine.measure_text("Native View Engine", 28.0, None);
    assert!(h_large > h_small * 1.8, "h_small={h_small}, h_large={h_large}");
    assert!(w_large > w_small * 1.8, "w_small={w_small}, w_large={w_large}");
}

#[test]
fn cosmic_engine_wraps_under_max_width_handles_newlines_and_unicode() {
    let engine = CosmicTextEngine::shared();

    let sample = "Native View Engine renders real HarfBuzz shaped proportional typography";
    let (unwrapped_w, unwrapped_h) = engine.measure_text(sample, 16.0, None);
    let (wrapped_w, wrapped_h) = engine.measure_text(sample, 16.0, Some(120.0));
    assert!(unwrapped_w > 200.0, "expected long line width > 200, got {unwrapped_w}");
    assert!(wrapped_w <= 120.0, "wrapped width must respect max_width=120, got {wrapped_w}");
    assert!(wrapped_h >= unwrapped_h * 2.0);

    let (_, h1) = engine.measure_text("Line 1", 16.0, None);
    let (_, h3) = engine.measure_text("Line 1\nLine 2\nLine 3", 16.0, None);
    assert!(h3 >= h1 * 2.5);

    let (mw0_w, mw0_h) = engine.measure_text("Probe\nLine", 16.0, Some(0.0));
    assert_eq!(mw0_w, 0.0);
    assert!(mw0_h.is_finite() && mw0_h > 0.0);
    let (nan_w, nan_h) = engine.measure_text("Fallback", f32::NAN, Some(f32::INFINITY));
    assert!(nan_w.is_finite() && nan_h.is_finite() && nan_h > 0.0);

    let (uni_w, uni_h) = engine.measure_text("Café — naïve • 日本語 🚀", 18.0, None);
    assert!(uni_w > 20.0 && uni_h > 18.0);
}

/// Renders one `DrawText` op (optionally clipped to `clip`) on a Skia CPU raster surface.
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
                // Coverage blends stay between background and foreground (Skia's gamma/contrast
                // hinting may overshoot a channel by a few levels).
                let in_range = |c: u8, a: u8, b: u8| c >= a.min(b).saturating_sub(8) && c <= a.max(b).saturating_add(8);
                assert!(
                    in_range(rgb.0, bg.r, fg.r) && in_range(rgb.1, bg.g, fg.g) && in_range(rgb.2, bg.b, fg.b),
                    "edge pixel {rgb:?} at ({x},{y}) is not a bg/fg blend"
                );
                antialiased_edge_count += 1;
            }
        }
    }
    assert!(exact_fg_count > 30, "exact_fg_count={exact_fg_count}");
    assert!(antialiased_edge_count > 30, "antialiased_edge_count={antialiased_edge_count}");

    let clip = LayoutRect { x: 30.0, y: 20.0, width: 40.0, height: 24.0 };
    let clip_buf =
        render_text(&engine, (200, 80, 1.0), clip, "WWWWWWWWWWWWWWWWWWWW", 22.0, (fg, bg), Some(clip));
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
fn cosmic_engine_falls_back_cleanly_to_bitmap_font_when_no_system_fonts_exist() {
    let fallback = Arc::new(CosmicTextEngine::new_without_system_fonts());
    assert!(!fallback.has_system_fonts());
    assert_eq!(fallback.loaded_font_count(), 0);

    let expected = BitmapFontTextMeasurer.measure_text("Fallback OK", 16.0, None);
    assert_eq!(fallback.measure_text("Fallback OK", 16.0, None), expected);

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
fn parses_font_weights_and_text_align_keywords() {
    assert_eq!(parse_font_weight("bold"), Some(700));
    assert_eq!(parse_font_weight("semibold"), Some(600));
    assert_eq!(parse_font_weight("medium"), Some(500));
    assert_eq!(parse_font_weight("normal"), Some(400));
    assert_eq!(parse_font_weight("100"), Some(100));
    assert_eq!(parse_font_weight("900"), Some(900));
    assert_eq!(parse_font_weight("1200"), Some(900));
    assert_eq!(parse_font_weight("50"), Some(100));
    assert_eq!(parse_font_weight("bogus"), None);

    assert_eq!(
        crate::text_cache::normalize_text_align(TextAlign::Start),
        TextAlign::Left
    );
    assert_eq!(
        crate::text_cache::normalize_text_align(TextAlign::Justify),
        TextAlign::Left
    );
    assert_eq!(
        crate::text_cache::normalize_text_align(TextAlign::Center),
        TextAlign::Center
    );
    assert_eq!(
        crate::text_cache::normalize_text_align(TextAlign::End),
        TextAlign::Right
    );
}

#[test]
fn non_finite_and_extreme_text_widths_never_panic_or_emit_non_finite_glyphs() {
    use crate::text::SkiaShapedRuns;

    let engine = CosmicTextEngine::shared();
    let extreme_vals = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0f32,
        -0.0f32,
        0.0f32,
        f32::MAX,
        1e20f32,
    ];
    let mut surface = CpuSkiaSurface::with_text_engine(128, 64, 1.0, Arc::clone(&engine))
        .expect("cpu skia surface");
    let mut runs = SkiaShapedRuns::default();

    for &fs in &extreme_vals {
        for &w in &extreme_vals {
            for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
                let (mw, mh) = engine.measure_text_with_weight("Edge probe 123", fs, 400, Some(w));
                assert!(mw.is_finite() && mh.is_finite(), "measure non-finite for fs={fs}, w={w}");

                engine.shape_for_skia_runs(
                    "Edge probe 123",
                    fs,
                    400,
                    align,
                    Some(w),
                    w,
                    &mut runs,
                );
                for g in &runs.glyphs {
                    assert!(
                        g.x.is_finite() && g.y.is_finite() && g.font_size.is_finite(),
                        "non-finite glyph for fs={fs}, w={w}, align={align:?}: {g:?}"
                    );
                }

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
                    text_align: align,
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
}

#[test]
fn skia_glyph_runs_match_cosmic_layout_across_rtl_emoji_ligatures_and_wrapped_align() {
    use crate::text::SkiaShapedRuns;
    use crate::text_cache::{layout_text, line_align_offset_logical, TextLayoutParams};

    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    type GlyphParityCase<'a> = (&'a str, f32, u16, TextAlign, Option<f32>, f32);
    let cases: &[GlyphParityCase<'_>] = &[
        ("مرحبا hello world", 16.0, 400, TextAlign::Left, Some(180.0), 180.0),
        ("Rocket 🚀 party 🎉 test", 16.0, 400, TextAlign::Left, Some(220.0), 220.0),
        ("fi fl ffi ffl office waffle", 18.0, 400, TextAlign::Left, Some(240.0), 240.0),
        (
            "Wrapped centered HarfBuzz parity line across multiple rows",
            14.0,
            500,
            TextAlign::Center,
            Some(130.0),
            130.0,
        ),
        (
            "Wrapped right-aligned HarfBuzz parity line across multiple rows",
            14.0,
            700,
            TextAlign::Right,
            Some(130.0),
            130.0,
        ),
    ];

    let mut skia_runs = SkiaShapedRuns::default();
    for &(text, fs, weight, align, wrap_w, align_w) in cases {
        let ok = engine.shape_for_skia_runs(
            text,
            fs,
            weight,
            align,
            wrap_w,
            align_w,
            &mut skia_runs,
        );
        assert!(ok, "expected system fonts for case {text:?}");
        assert!(!skia_runs.glyphs.is_empty(), "expected glyphs for {text:?}");

        let params = TextLayoutParams::new(fs, weight, align, wrap_w, align_w);
        let mut soft_positions = Vec::new();
        {
            let mut font_system = engine.lock_font_system();
            let buffer = layout_text(&mut font_system, text, params);
            for run in buffer.layout_runs() {
                let align_x =
                    line_align_offset_logical(params.text_align, params.align_width, run.line_w);
                let origin = (align_x, run.line_y);
                for glyph in run.glyphs {
                    let phys = glyph.physical(origin, 1.0);
                    soft_positions.push((glyph.font_id, glyph.glyph_id, phys.x as f32, phys.y as f32));
                }
            }
        }

        assert_eq!(
            skia_runs.glyphs.len(),
            soft_positions.len(),
            "glyph count mismatch for {text:?}"
        );
        for (idx, (sk, &(sf_id, sg_id, sx, sy))) in
            skia_runs.glyphs.iter().zip(soft_positions.iter()).enumerate()
        {
            assert_eq!(sk.font_id, sf_id, "font_id mismatch at glyph {idx} for {text:?}");
            assert_eq!(sk.glyph_id, sg_id, "glyph_id mismatch at glyph {idx} for {text:?}");
            assert!(
                (sk.x - sx).abs() <= 1.0 && (sk.y - sy).abs() <= 1.0,
                "position mismatch >1px at glyph {idx} for {text:?}: skia=({},{}) soft=({sx},{sy})",
                sk.x,
                sk.y
            );
        }
    }
}

#[test]
fn custom_font_source_loading_and_harfbuzz_metrics_caret_hit_test() {
    use nativeview_layout::{TextMeasurer, TextStyle};
    use nativeview_resources::{
        AssetBytes, FontFaceData, FontQuery, FontSource, FontSourceChain, MemoryFontSource,
    };

    let shared = CosmicTextEngine::shared();
    if !shared.has_system_fonts() {
        return;
    }

    // Extract a real system font face via `CosmicFontSource` (proving read-back from `fontdb`).
    let first_family = {
        let fs = shared.lock_font_system();
        fs.db()
            .faces()
            .find_map(|f| f.families.first().map(|(name, _)| name.clone()))
            .expect("at least one system font family")
    };
    let cosmic_source = crate::CosmicFontSource::new(Arc::clone(&shared));
    let extracted = cosmic_source
        .load_font(&FontQuery::new(&first_family))
        .expect("CosmicFontSource should resolve installed family")
        .expect("face bytes readable");
    assert!(!extracted.bytes.is_empty());

    // Register those real font bytes under a synthetic family name in `MemoryFontSource`
    // and bootstrap an otherwise empty `CosmicTextEngine::new_without_system_fonts()`.
    let mem = Arc::new(MemoryFontSource::named("test-custom-font"));
    mem.register_face(FontFaceData::new(
        "NvCustomTestFont",
        AssetBytes::Owned(extracted.bytes.as_ref().to_vec()),
    ));
    let chain = FontSourceChain::new();
    chain.register(mem as Arc<dyn FontSource>);
    let resolved = chain
        .load_font(&FontQuery::new("NvCustomTestFont"))
        .expect("memory source hit")
        .expect("ok");

    let empty_engine = CosmicTextEngine::new_without_system_fonts();
    assert!(!empty_engine.has_system_fonts());
    assert_eq!(empty_engine.loaded_font_count(), 0);
    let added = empty_engine.load_font_face(&resolved);
    assert!(added >= 1, "expected >= 1 face added, got {added}");
    assert!(empty_engine.has_system_fonts());
    assert!(empty_engine.loaded_font_count() >= added);

    // Exact HarfBuzz baselines, caret geometry, and hit-test round-trip on the loaded engine.
    let style = TextStyle::sized(20.0);
    let metrics = empty_engine.measure_metrics("Hello\nWorld", &style, None);
    assert_eq!(metrics.line_count, 2);
    assert!(metrics.width > 10.0 && metrics.height > 30.0);
    assert!(
        metrics.first_baseline > 0.0 && metrics.first_baseline < metrics.last_baseline,
        "expected 0 < first_baseline < last_baseline, got {metrics:?}"
    );
    assert!(metrics.last_baseline < metrics.height);

    let line = "Hello";
    let mut prev_x = -1.0f32;
    for byte_idx in 0..=line.len() {
        let caret = empty_engine.caret_rect(line, &style, None, byte_idx);
        assert!(caret.height > 0.0);
        assert!(caret.x >= prev_x, "caret x must be non-decreasing: {prev_x} -> {}", caret.x);
        if byte_idx < line.len() {
            let hit = empty_engine.hit_test_offset(
                line,
                &style,
                None,
                caret.x + 0.5,
                caret.y + caret.height * 0.5,
            );
            assert_eq!(hit.byte_offset, byte_idx, "hit_test_offset mismatch at byte {byte_idx}");
        }
        prev_x = caret.x;
    }
}
