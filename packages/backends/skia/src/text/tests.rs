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

    // `Some(0.0)` is a min-content probe: the longest word, never 0 (see `min_content_tests`).
    let (mw0_w, mw0_h) = engine.measure_text("Probe\nLine", 16.0, Some(0.0));
    assert_eq!(mw0_w, engine.measure_text("Probe", 16.0, None).0);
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
    use crate::text_cache::{layout_text_with_family, line_align_offset_logical, TextLayoutParams};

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
            let buffer = layout_text_with_family(&mut font_system, text, params, "");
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

    // Build a deterministic, self-contained synthetic TrueType font (ASCII + Hebrew) so this
    // test NEVER silently skips even in fontless CI containers.
    let regular_ttf = build_minimal_test_ttf("NvTestMono", 400, false);
    let bold_italic_ttf = build_minimal_test_ttf("NvTestBold", 700, true);

    let mem = Arc::new(MemoryFontSource::named("test-custom-font"));
    mem.register_face(FontFaceData::new(
        "NvTestMono",
        AssetBytes::Owned(regular_ttf),
    ));
    let chain = FontSourceChain::new();
    chain.register(mem as Arc<dyn FontSource>);
    let resolved = chain
        .load_font(&FontQuery::new("NvTestMono"))
        .expect("memory source hit")
        .expect("ok");

    let empty_engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
    assert!(!empty_engine.has_system_fonts());
    assert_eq!(empty_engine.loaded_font_count(), 0);
    assert_eq!(empty_engine.font_epoch(), 0);
    let added = empty_engine.load_font_face(resolved);
    assert_eq!(added, 1, "expected 1 face added from synthetic TTF, got {added}");
    assert!(empty_engine.has_system_fonts());
    assert_eq!(empty_engine.loaded_font_count(), 1);
    assert_eq!(empty_engine.font_epoch(), 1);

    // P1-4: CosmicFontSource reports actual matched face weight/italic from `db.face(id)`.
    let cosmic_source = crate::CosmicFontSource::new(Arc::clone(&empty_engine));
    let fallback_meta = cosmic_source
        .load_font(&FontQuery::new("NvTestMono").with_weight(700).with_italic(true))
        .expect("NvTestMono found")
        .expect("ok");
    assert_eq!(fallback_meta.weight, 400);
    assert!(!fallback_meta.italic);

    let added_bi = empty_engine.load_font_bytes(bold_italic_ttf);
    assert_eq!(added_bi, 1);
    assert_eq!(empty_engine.font_epoch(), 2);
    let exact_bi = cosmic_source
        .load_font(&FontQuery::new("NvTestBold").with_weight(400).with_italic(false))
        .expect("NvTestBold found")
        .expect("ok");
    assert_eq!(exact_bi.weight, 700);
    assert!(exact_bi.italic);

    // P1-2: `measure` and `measure_metrics` share the unified cached HarfBuzz pipeline and never diverge.
    let style = TextStyle {
        font_family: "NvTestMono",
        font_size: 20.0,
        ..TextStyle::default()
    };
    let metrics = empty_engine.measure_metrics("Hello\nWorld", &style, None);
    let (mw, mh) = empty_engine.measure("Hello\nWorld", &style, None);
    assert_eq!((mw, mh), (metrics.width, metrics.height));
    assert_eq!(metrics.line_count, 2);
    assert!(metrics.width > 10.0 && metrics.height > 30.0);
    assert!(
        metrics.first_baseline > 0.0 && metrics.first_baseline < metrics.last_baseline,
        "expected 0 < first_baseline < last_baseline, got {metrics:?}"
    );
    assert!(metrics.last_baseline < metrics.height);

    // font_size == 0.0 returns zeroed metrics, caret, and hit position.
    let zero_style = TextStyle { font_size: 0.0, ..style };
    assert_eq!(empty_engine.measure("Hello", &zero_style, None), (0.0, 0.0));
    assert_eq!(empty_engine.measure_metrics("Hello", &zero_style, None), nativeview_layout::TextMetrics::default());
    assert_eq!(empty_engine.caret_rect("Hello", &zero_style, None, 2), nativeview_layout::CaretRect::default());
    assert_eq!(
        empty_engine.hit_test_offset("Hello", &zero_style, None, 10.0, 5.0),
        nativeview_layout::TextHitPosition::default()
    );

    // LTR single-line caret & hit-test round-trip.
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

    // P0-2: Soft-wrapped visual runs — caret and click past visual line 0 end stay on line 0!
    // At font_size=20 and 600/1000 UPM advance, each char is 12px wide; "Hello" = 60px, "Hello World" = 126px.
    let wrapped = "Hello World";
    let w_metrics = empty_engine.measure_metrics(wrapped, &style, Some(72.0));
    assert_eq!(w_metrics.line_count, 2, "expected 2 wrapped lines, got {w_metrics:?}");
    let c_h = empty_engine.caret_rect(wrapped, &style, Some(72.0), 0);
    let c_w = empty_engine.caret_rect(wrapped, &style, Some(72.0), 6);
    assert_eq!(c_h.y, 0.0);
    assert!(c_w.y > c_h.y, "byte 6 ('W') must lie on wrapped visual line 1: c_h={c_h:?}, c_w={c_w:?}");
    let hit_line0_right = empty_engine.hit_test_offset(wrapped, &style, Some(72.0), 500.0, c_h.height * 0.5);
    assert!(
        hit_line0_right.byte_offset <= 6 && hit_line0_right.byte_offset >= 5,
        "clicking past visual line 0 must return line 0 end (5 or 6), got {hit_line0_right:?}"
    );
    let hit_line1_right = empty_engine.hit_test_offset(wrapped, &style, Some(72.0), 500.0, c_w.y + c_w.height * 0.5);
    assert_eq!(hit_line1_right.byte_offset, wrapped.len());

    // P0-2: CRLF (`\r\n`), standalone `\r`, and empty middle paragraph.
    let crlf = "ab\r\n\r\ncd\ref";
    let c_ab = empty_engine.caret_rect(crlf, &style, None, 0);
    let c_empty = empty_engine.caret_rect(crlf, &style, None, 4);
    let c_cd = empty_engine.caret_rect(crlf, &style, None, 6);
    let c_ef = empty_engine.caret_rect(crlf, &style, None, 9);
    assert_eq!(c_ab.y, 0.0);
    assert!(c_empty.y > c_ab.y && c_empty.x == 0.0, "empty middle line caret={c_empty:?}");
    assert!(c_cd.y > c_empty.y && c_cd.x == 0.0, "line 2 caret={c_cd:?}");
    assert!(c_ef.y > c_cd.y && c_ef.x == 0.0, "line 3 after standalone CR caret={c_ef:?}");
    let hit_cd = empty_engine.hit_test_offset(crlf, &style, None, 1.0, c_cd.y + 4.0);
    assert_eq!(hit_cd.byte_offset, 6);
    let hit_ef = empty_engine.hit_test_offset(crlf, &style, None, 1.0, c_ef.y + 4.0);
    assert_eq!(hit_ef.byte_offset, 9);

    // P0-2: max_lines clamps measure, caret, and hit-test consistently.
    let clamped = TextStyle { max_lines: 1, ..style };
    let m_clamped = empty_engine.measure_metrics("Hello\nWorld", &clamped, None);
    assert_eq!(m_clamped.line_count, 1);
    assert_eq!(empty_engine.measure("Hello\nWorld", &clamped, None), (m_clamped.width, m_clamped.height));
    let caret_clipped = empty_engine.caret_rect("Hello\nWorld", &clamped, None, 11);
    let caret_l0_end = empty_engine.caret_rect("Hello\nWorld", &clamped, None, 5);
    assert_eq!(caret_clipped, caret_l0_end);
    let hit_clipped = empty_engine.hit_test_offset("Hello\nWorld", &clamped, None, 500.0, 200.0);
    assert_eq!(hit_clipped.byte_offset, 5);

    // P0-2: RTL Hebrew (`"שלום"`, 4 chars = 8 UTF-8 bytes) — caret moves right-to-left, and
    // clicking past visual left/right edges returns logical end (8, trailing=true) / start (0, trailing=false).
    let rtl = "שלום";
    let rtl_start = empty_engine.caret_rect(rtl, &style, None, 0);
    let rtl_end = empty_engine.caret_rect(rtl, &style, None, rtl.len());
    assert!(
        rtl_start.x > rtl_end.x,
        "RTL logical start must be visually right of logical end: start={rtl_start:?}, end={rtl_end:?}"
    );
    let hit_rtl_left = empty_engine.hit_test_offset(rtl, &style, None, -5.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_left.byte_offset, rtl.len());
    assert!(hit_rtl_left.trailing);
    let hit_rtl_right = empty_engine.hit_test_offset(rtl, &style, None, 500.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_right.byte_offset, 0);
    assert!(!hit_rtl_right.trailing);

    // P1-2: `font_epoch` invalidates `SkiaCanvasRenderer` cached `TextBlob`s & `base_typefaces`.
    let renderer = crate::gpu::SkiaCanvasRenderer::with_text_engine(Arc::clone(&empty_engine));
    let _ = renderer.build_cached_text_blob("Hello", 20.0, 400, TextAlign::Left, None, 0.0);
    let stats_before = renderer.cache_stats();
    assert!(stats_before.text_blob_entries >= 1 || stats_before.typeface_entries >= 1);
    let extra_ttf = build_minimal_test_ttf("NvTestExtra", 500, false);
    assert_eq!(empty_engine.load_font_bytes(extra_ttf), 1);
    assert_eq!(empty_engine.font_epoch(), 3);
    renderer.reset_cache_stats();
    let _ = renderer.build_cached_text_blob("Hello", 20.0, 400, TextAlign::Left, None, 0.0);
    let stats_after = renderer.cache_stats();
    assert_eq!(
        stats_after.text_blob_hits, 0,
        "TextBlob cache must invalidate when CosmicTextEngine::font_epoch advances: {stats_after:?}"
    );
    assert!(stats_after.text_blob_misses >= 1);
}

/// Builds a compact, spec-compliant TrueType font in memory supporting printable ASCII
/// (`U+0020..=U+007E`) and Hebrew (`U+05D0..=U+05EA`) with deterministic metrics (1000 UPM,
/// 600-unit advance for glyphs, 300-unit space) so HarfBuzz/Skia tests never depend on host fonts.
fn build_minimal_test_ttf(family: &str, weight: u16, italic: bool) -> Vec<u8> {
    const NUM_GLYPHS: u16 = 123; // 0=.notdef, 1..=95=ASCII 0x20..=0x7E, 96..=122=Hebrew 0x05D0..=0x05EA
    fn push_u16(b: &mut Vec<u8>, v: u16) { b.extend_from_slice(&v.to_be_bytes()); }
    fn push_i16(b: &mut Vec<u8>, v: i16) { b.extend_from_slice(&v.to_be_bytes()); }
    fn push_u32(b: &mut Vec<u8>, v: u32) { b.extend_from_slice(&v.to_be_bytes()); }
    fn checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut arr = [0u8; 4];
            arr[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(arr));
        }
        sum
    }

    // 1. head (54 bytes)
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // version
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magicNumber
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes()); // flags
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[36..38].copy_from_slice(&0i16.to_be_bytes()); // xMin
    head[38..40].copy_from_slice(&(-200i16).to_be_bytes()); // yMin
    head[40..42].copy_from_slice(&600i16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&800i16.to_be_bytes()); // yMax
    let mac_style = u16::from(weight >= 600) | (u16::from(italic) << 1);
    head[44..46].copy_from_slice(&mac_style.to_be_bytes());
    head[46..48].copy_from_slice(&8u16.to_be_bytes()); // lowestRecPPEM

    // 2. hhea (36 bytes)
    let mut hhea = Vec::with_capacity(36);
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 800); // ascent
    push_i16(&mut hhea, -200); // descent
    push_i16(&mut hhea, 0); // lineGap
    push_u16(&mut hhea, 600); // advanceWidthMax
    hhea.extend_from_slice(&[0u8; 22]);
    push_u16(&mut hhea, NUM_GLYPHS); // numberOfHMetrics

    // 3. maxp (32 bytes)
    let mut maxp = Vec::with_capacity(32);
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, NUM_GLYPHS);
    push_u16(&mut maxp, 4); // maxPoints
    push_u16(&mut maxp, 1); // maxContours
    maxp.resize(32, 0);

    // 4. OS/2 (96 bytes, version 4)
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes()); // version
    os2[2..4].copy_from_slice(&600i16.to_be_bytes()); // xAvgCharWidth
    os2[4..6].copy_from_slice(&weight.to_be_bytes()); // usWeightClass
    os2[6..8].copy_from_slice(&5u16.to_be_bytes()); // usWidthClass (Normal)
    let fs_sel: u16 = match (weight >= 600, italic) {
        (true, true) => 0x0021,
        (true, false) => 0x0020,
        (false, true) => 0x0001,
        (false, false) => 0x0040,
    };
    os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());
    os2[64..66].copy_from_slice(&0x0020u16.to_be_bytes()); // usFirstCharIndex
    os2[66..68].copy_from_slice(&0x05EAu16.to_be_bytes()); // usLastCharIndex
    os2[68..70].copy_from_slice(&800i16.to_be_bytes()); // sTypoAscender
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes()); // sTypoDescender
    os2[74..76].copy_from_slice(&800u16.to_be_bytes()); // usWinAscent
    os2[76..78].copy_from_slice(&200u16.to_be_bytes()); // usWinDescent
    os2[86..88].copy_from_slice(&500i16.to_be_bytes()); // sxHeight
    os2[88..90].copy_from_slice(&700i16.to_be_bytes()); // sCapHeight

    // 5. hmtx
    let mut hmtx = Vec::with_capacity(usize::from(NUM_GLYPHS) * 4);
    for gid in 0..NUM_GLYPHS {
        push_u16(&mut hmtx, if gid == 1 { 300 } else { 600 });
        push_i16(&mut hmtx, 0);
    }

    // 6. cmap (format 4: ASCII 0x0020..=0x007E -> 1..=95, Hebrew 0x05D0..=0x05EA -> 96..=122, 0xFFFF sentinel)
    let mut fmt4 = Vec::new();
    let seg_count = 3u16;
    push_u16(&mut fmt4, 4); // format
    push_u16(&mut fmt4, 16 + seg_count * 8); // length
    push_u16(&mut fmt4, 0); // language
    push_u16(&mut fmt4, seg_count * 2); // segCountX2
    push_u16(&mut fmt4, 4); // searchRange
    push_u16(&mut fmt4, 1); // entrySelector
    push_u16(&mut fmt4, 2); // rangeShift
    for end in [0x007Eu16, 0x05EAu16, 0xFFFFu16] { push_u16(&mut fmt4, end); }
    push_u16(&mut fmt4, 0); // reservedPad
    for start in [0x0020u16, 0x05D0u16, 0xFFFFu16] { push_u16(&mut fmt4, start); }
    for delta in [1i16 - 0x0020i16, 96i16 - 0x05D0i16, 1i16] { push_i16(&mut fmt4, delta); }
    for _ in 0..seg_count { push_u16(&mut fmt4, 0); } // idRangeOffset
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0); // version
    push_u16(&mut cmap, 1); // numTables
    push_u16(&mut cmap, 3); // platformID = Windows
    push_u16(&mut cmap, 1); // encodingID = Unicode BMP
    push_u32(&mut cmap, 12); // offset
    cmap.extend_from_slice(&fmt4);

    // 7. glyf (one minimal non-empty 4-point square glyph shared by `.notdef` via loca) & loca (short format)
    let mut glyf = Vec::new();
    push_i16(&mut glyf, 1); // numberOfContours
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 0); push_i16(&mut glyf, 550); push_i16(&mut glyf, 700);
    push_u16(&mut glyf, 3); // endPtsOfContours[0]
    push_u16(&mut glyf, 0); // instructionLength
    glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]); // flags: 4 on-curve points, 16-bit deltas
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 500); push_i16(&mut glyf, 0); push_i16(&mut glyf, -500);
    push_i16(&mut glyf, 0); push_i16(&mut glyf, 0); push_i16(&mut glyf, 700); push_i16(&mut glyf, 0);
    while glyf.len() % 4 != 0 { glyf.push(0); }
    let g_off = (glyf.len() / 2) as u16;
    let mut loca = Vec::with_capacity((usize::from(NUM_GLYPHS) + 1) * 2);
    push_u16(&mut loca, 0);
    for _ in 1..=NUM_GLYPHS { push_u16(&mut loca, g_off); }

    // 8. name (platform 3 encoding 1 UTF-16BE: family, subfamily, full, postscript)
    let subfam = match (weight >= 600, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let entries: [(u16, &str); 4] = [(1, family), (2, subfam), (4, family), (6, family)];
    let mut name_strings = Vec::new();
    let mut name = Vec::new();
    push_u16(&mut name, 0); // format
    push_u16(&mut name, entries.len() as u16);
    push_u16(&mut name, 6 + (entries.len() as u16) * 12);
    for (nid, s) in entries {
        let off = name_strings.len() as u16;
        for u in s.encode_utf16() { push_u16(&mut name_strings, u); }
        let len = (name_strings.len() as u16) - off;
        push_u16(&mut name, 3); // Windows
        push_u16(&mut name, 1); // Unicode BMP
        push_u16(&mut name, 0x0409); // en-US
        push_u16(&mut name, nid);
        push_u16(&mut name, len);
        push_u16(&mut name, off);
    }
    name.extend_from_slice(&name_strings);

    // 9. post (32 bytes, version 3.0)
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    // Assemble SFNT table directory (sorted strictly by ASCII tag).
    let tables: [([u8; 4], Vec<u8>); 10] = [
        (*b"OS/2", os2), (*b"cmap", cmap), (*b"glyf", glyf), (*b"head", head),
        (*b"hhea", hhea), (*b"hmtx", hmtx), (*b"loca", loca), (*b"maxp", maxp),
        (*b"name", name), (*b"post", post),
    ];
    let n = tables.len() as u16;
    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, n);
    push_u16(&mut out, 128); // searchRange
    push_u16(&mut out, 3); // entrySelector
    push_u16(&mut out, n * 16 - 128); // rangeShift

    let mut offset = 12usize + usize::from(n) * 16;
    let mut head_offset = 0usize;
    for (tag, data) in &tables {
        if tag == b"head" { head_offset = offset; }
        out.extend_from_slice(tag);
        push_u32(&mut out, checksum(data));
        push_u32(&mut out, offset as u32);
        push_u32(&mut out, data.len() as u32);
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 { out.push(0); }
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_offset + 8..head_offset + 12].copy_from_slice(&adj.to_be_bytes());
    out
}

#[test]
fn resolve_css_font_family_walks_full_fallback_list_and_matches_case_insensitively() {
    use cosmic_text::Family;
    use crate::text_paragraph::resolve_css_font_family;

    let engine = CosmicTextEngine::new_without_system_fonts();
    assert_eq!(engine.load_font_bytes(build_minimal_test_ttf("NvEditorialSerif", 400, false)), 1);

    let fs = engine.lock_font_system();
    let db = fs.db();

    // Missing first tokens skip forward to an installed family (case-insensitive, quoted or unquoted).
    assert_eq!(
        resolve_css_font_family(db, "\"NonExistent999\", 'nveditorialserif', serif"),
        Family::Name("nveditorialserif")
    );
    // When no named family is installed, falls through to the CSS generic keyword.
    assert_eq!(
        resolve_css_font_family(db, "\"NoFontA\", \"NoFontB\", ui-serif, serif"),
        Family::Serif
    );
    assert_eq!(
        resolve_css_font_family(db, "\"NoFontA\", \"NoFontB\", ui-monospace, monospace"),
        Family::Monospace
    );
    assert_eq!(
        resolve_css_font_family(db, "system-ui, -apple-system, sans-serif"),
        Family::SansSerif
    );
    // Empty / all-missing without generic defaults cleanly to SansSerif.
    assert_eq!(resolve_css_font_family(db, ""), Family::SansSerif);
    assert_eq!(
        resolve_css_font_family(db, "\"MissingA\", \"MissingB\""),
        Family::SansSerif
    );
}

#[test]
fn set_locale_clears_caches_and_stays_consistent_under_concurrent_measure() {
    let eng = Arc::new(CosmicTextEngine::new_with_locale("zh-CN"));
    if !eng.has_system_fonts() { return; }
    let sample = "直骨海門語";
    let _ = eng.measure_text(sample, 24.0, None);
    assert!(eng.measure_cache_len() > 0);
    let epoch0 = eng.font_epoch();
    eng.set_locale("ja-JP");
    assert_eq!(eng.font_epoch(), epoch0 + 1);
    assert_eq!(eng.measure_cache_len(), 0);

    let barrier = Arc::new(std::sync::Barrier::new(3));
    let mut handles = Vec::new();
    for tid in 0..3 {
        let (e, b) = (Arc::clone(&eng), Arc::clone(&barrier));
        handles.push(std::thread::spawn(move || {
            b.wait();
            for i in 0..20 {
                if tid == 0 {
                    e.set_locale(if i % 2 == 0 { "zh-TW" } else { "ja-JP" });
                } else {
                    let (w, h) = e.measure_text(sample, 24.0, None);
                    assert!(w > 0.0 && h > 0.0);
                }
            }
        }));
    }
    for h in handles { h.join().unwrap(); }
    assert!(eng.has_system_fonts() && eng.loaded_font_count() > 0);
}
