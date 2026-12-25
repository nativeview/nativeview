use std::sync::Arc;

use nativeview_layout::{StyledRange, TextMeasurer, TextStyle};

use crate::cache::{
    layout_text_with_family, line_align_offset_logical, normalize_text_align, TextLayoutParams,
};
use crate::{parse_font_weight, BitmapFontTextMeasurer, CosmicFontSource, CosmicTextEngine, ShapedRuns, TextAlign};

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
    assert_eq!(mw0_w, engine.measure_text("Probe", 16.0, None).0);
    assert!(mw0_h.is_finite() && mw0_h > 0.0);
    let (nan_w, nan_h) = engine.measure_text("Fallback", f32::NAN, Some(f32::INFINITY));
    assert!(nan_w.is_finite() && nan_h.is_finite() && nan_h > 0.0);

    let (uni_w, uni_h) = engine.measure_text("Café — naïve • 日本語 🚀", 18.0, None);
    assert!(uni_w > 20.0 && uni_h > 18.0);
}

#[test]
fn cosmic_engine_falls_back_cleanly_to_bitmap_font_when_no_system_fonts_exist() {
    let fallback = Arc::new(CosmicTextEngine::new_without_system_fonts());
    assert!(!fallback.has_system_fonts());
    assert_eq!(fallback.loaded_font_count(), 0);
    let expected = BitmapFontTextMeasurer.measure_text("Fallback OK", 16.0, None);
    assert_eq!(fallback.measure_text("Fallback OK", 16.0, None), expected);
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

    assert_eq!(normalize_text_align(TextAlign::Start), TextAlign::Left);
    assert_eq!(normalize_text_align(TextAlign::Justify), TextAlign::Left);
    assert_eq!(normalize_text_align(TextAlign::Center), TextAlign::Center);
    assert_eq!(normalize_text_align(TextAlign::End), TextAlign::Right);
}

#[test]
fn non_finite_and_extreme_text_widths_never_panic_or_emit_non_finite_glyphs() {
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
    let mut runs = ShapedRuns::default();
    for &fs in &extreme_vals {
        for &w in &extreme_vals {
            for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
                let (mw, mh) = engine.measure_text_with_weight("Edge probe 123", fs, 400, Some(w));
                assert!(mw.is_finite() && mh.is_finite(), "measure non-finite for fs={fs}, w={w}");
                engine.shape_runs("Edge probe 123", fs, 400, align, Some(w), w, &mut runs);
                for g in &runs.glyphs {
                    assert!(
                        g.x.is_finite() && g.y.is_finite() && g.font_size.is_finite(),
                        "non-finite glyph for fs={fs}, w={w}, align={align:?}: {g:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn shaped_runs_match_cosmic_layout_across_rtl_emoji_ligatures_and_wrapped_align() {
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

    let mut shaped_runs = ShapedRuns::default();
    for &(text, fs, weight, align, wrap_w, align_w) in cases {
        let ok = engine.shape_runs(text, fs, weight, align, wrap_w, align_w, &mut shaped_runs);
        assert!(ok, "expected system fonts for case {text:?}");
        assert!(!shaped_runs.glyphs.is_empty(), "expected glyphs for {text:?}");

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
            shaped_runs.glyphs.len(),
            soft_positions.len(),
            "glyph count mismatch for {text:?}"
        );
        for (idx, (sk, &(sf_id, sg_id, sx, sy))) in
            shaped_runs.glyphs.iter().zip(soft_positions.iter()).enumerate()
        {
            assert_eq!(sk.font_id, sf_id, "font_id mismatch at glyph {idx} for {text:?}");
            assert_eq!(sk.glyph_id, sg_id, "glyph_id mismatch at glyph {idx} for {text:?}");
            assert!(
                (sk.x - sx).abs() <= 1.0 && (sk.y - sy).abs() <= 1.0,
                "position mismatch >1px at glyph {idx} for {text:?}: shaped=({},{}) soft=({sx},{sy})",
                sk.x,
                sk.y
            );
        }
    }
}

/// A box of a fractional width, or exactly as wide as its longest line, holds every painted line.
#[test]
fn painted_text_breaks_the_lines_it_was_measured_with() {
    let engine = CosmicTextEngine::new();
    if !engine.has_system_fonts() {
        return;
    }
    let text = "one text of several words that wraps at a different place for almost every width";
    let line_height = crate::line_height_for(14.0);
    let mut shaped = ShapedRuns::default();
    for step in 0..400 {
        let width = 60.0 + step as f32 * 0.3;
        let (_, height) = engine.measure_text_uncached(text, 14.0, 400, Some(width));
        assert!(engine.shape_runs(text, 14.0, 400, TextAlign::Left, Some(width), width, &mut shaped));
        let painted = shaped.glyphs.iter().map(|g| (g.y / line_height) as usize).max().unwrap_or(0) + 1;
        let measured = (height / line_height).round() as usize;
        assert_eq!(painted, measured, "lines at a width of {width}");
    }
}

#[test]
fn custom_font_source_loading_and_harfbuzz_metrics_caret_hit_test() {
    use nativeview_layout::{TextMeasurer, TextStyle};
    use nativeview_resources::{
        AssetBytes, FontFaceData, FontQuery, FontSource, FontSourceChain, MemoryFontSource,
    };

    let regular_ttf = build_minimal_test_ttf("NvTestMono", 400, false, false);
    let bold_italic_ttf = build_minimal_test_ttf("NvTestBold", 700, true, false);

    let mem = Arc::new(MemoryFontSource::named("test-custom-font"));
    mem.register_face(FontFaceData::new("NvTestMono", AssetBytes::Owned(regular_ttf)));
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
    assert_eq!(empty_engine.load_font_face(resolved), 1);
    assert!(empty_engine.has_system_fonts());
    assert_eq!(empty_engine.loaded_font_count(), 1);
    assert_eq!(empty_engine.font_epoch(), 1);

    let cosmic_source = CosmicFontSource::new(Arc::clone(&empty_engine));
    let fallback_meta = cosmic_source
        .load_font(&FontQuery::new("NvTestMono").with_weight(700).with_italic(true))
        .expect("NvTestMono found")
        .expect("ok");
    assert_eq!(fallback_meta.weight, 400);
    assert!(!fallback_meta.italic);

    assert_eq!(empty_engine.load_font_bytes(bold_italic_ttf), 1);
    assert_eq!(empty_engine.font_epoch(), 2);
    let exact_bi = cosmic_source
        .load_font(&FontQuery::new("NvTestBold").with_weight(400).with_italic(false))
        .expect("NvTestBold found")
        .expect("ok");
    assert_eq!(exact_bi.weight, 700);
    assert!(exact_bi.italic);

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
    assert!(metrics.first_baseline > 0.0 && metrics.first_baseline < metrics.last_baseline);
    assert!(metrics.last_baseline < metrics.height);

    let zero_style = TextStyle { font_size: 0.0, ..style };
    assert_eq!(empty_engine.measure("Hello", &zero_style, None), (0.0, 0.0));
    assert_eq!(empty_engine.measure_metrics("Hello", &zero_style, None), nativeview_layout::TextMetrics::default());
    assert_eq!(empty_engine.caret_rect("Hello", &zero_style, None, 2), nativeview_layout::CaretRect::default());
    assert_eq!(
        empty_engine.hit_test_offset("Hello", &zero_style, None, 10.0, 5.0),
        nativeview_layout::TextHitPosition::default()
    );

    let line = "Hello";
    let mut prev_x = -1.0f32;
    for byte_idx in 0..=line.len() {
        let caret = empty_engine.caret_rect(line, &style, None, byte_idx);
        assert!(caret.height > 0.0);
        assert!(caret.x >= prev_x);
        if byte_idx < line.len() {
            let hit = empty_engine.hit_test_offset(line, &style, None, caret.x + 0.5, caret.y + caret.height * 0.5);
            assert_eq!(hit.byte_offset, byte_idx);
        }
        prev_x = caret.x;
    }

    let wrapped = "Hello World";
    let w_metrics = empty_engine.measure_metrics(wrapped, &style, Some(72.0));
    assert_eq!(w_metrics.line_count, 2);
    let c_h = empty_engine.caret_rect(wrapped, &style, Some(72.0), 0);
    let c_w = empty_engine.caret_rect(wrapped, &style, Some(72.0), 6);
    assert_eq!(c_h.y, 0.0);
    assert!(c_w.y > c_h.y);
    let hit_line0_right = empty_engine.hit_test_offset(wrapped, &style, Some(72.0), 500.0, c_h.height * 0.5);
    assert!(hit_line0_right.byte_offset <= 6 && hit_line0_right.byte_offset >= 5);
    let hit_line1_right = empty_engine.hit_test_offset(wrapped, &style, Some(72.0), 500.0, c_w.y + c_w.height * 0.5);
    assert_eq!(hit_line1_right.byte_offset, wrapped.len());

    let crlf = "ab\r\n\r\ncd\ref";
    let c_ab = empty_engine.caret_rect(crlf, &style, None, 0);
    let c_empty = empty_engine.caret_rect(crlf, &style, None, 4);
    let c_cd = empty_engine.caret_rect(crlf, &style, None, 6);
    let c_ef = empty_engine.caret_rect(crlf, &style, None, 9);
    assert_eq!(c_ab.y, 0.0);
    assert!(c_empty.y > c_ab.y && c_empty.x == 0.0);
    assert!(c_cd.y > c_empty.y && c_cd.x == 0.0);
    assert!(c_ef.y > c_cd.y && c_ef.x == 0.0);
    assert_eq!(empty_engine.hit_test_offset(crlf, &style, None, 1.0, c_cd.y + 4.0).byte_offset, 6);
    assert_eq!(empty_engine.hit_test_offset(crlf, &style, None, 1.0, c_ef.y + 4.0).byte_offset, 9);

    let clamped = TextStyle { max_lines: 1, ..style };
    let m_clamped = empty_engine.measure_metrics("Hello\nWorld", &clamped, None);
    assert_eq!(m_clamped.line_count, 1);
    assert_eq!(empty_engine.measure("Hello\nWorld", &clamped, None), (m_clamped.width, m_clamped.height));
    assert_eq!(empty_engine.caret_rect("Hello\nWorld", &clamped, None, 11), empty_engine.caret_rect("Hello\nWorld", &clamped, None, 5));
    assert_eq!(empty_engine.hit_test_offset("Hello\nWorld", &clamped, None, 500.0, 200.0).byte_offset, 5);

    // Lines tile the text, and every caret stands on its line.
    for (sample, width) in [
        (wrapped, Some(72.0)),
        (crlf, None),
        ("a\n\nb", None),
        ("a\n", None),
        ("", None),
        ("one two three four five", Some(90.0)),
        ("שלום one עולם two", Some(60.0)),
    ] {
        let layout = empty_engine.text_layout(sample, &style, &[], width);
        let lines = &layout.lines;
        assert_eq!(lines.first().map(|l| l.start), Some(0), "{sample:?}");
        assert_eq!(lines.last().map(|l| l.end), Some(sample.len()), "{sample:?}");
        for pair in lines.windows(2) {
            let between = &sample[pair[0].end..pair[1].start];
            assert!(["", "\n", "\r", "\r\n"].contains(&between), "{between:?}");
            assert!(pair[1].y > pair[0].y);
        }
        for (ix, line) in lines.iter().enumerate() {
            assert_eq!(layout.line_at(line.start), ix);
            assert_eq!(layout.caret(sample, line.start).y, line.y);
            // Going down to a line and asking for the same x again changes nothing.
            for x in [0.0, 13.0, 40.0, 500.0] {
                let hit = layout.hit_line(sample, ix, x).byte_offset;
                assert!((line.start..=line.end).contains(&hit), "{sample:?} {hit}");
            }
        }
        for at in nativeview_engine::editing::grapheme_boundaries(sample) {
            let caret = layout.caret(sample, at);
            assert_eq!(caret, empty_engine.caret_rect(sample, &style, width, at));
        }
    }
    let layout = empty_engine.text_layout(wrapped, &style, &[], Some(72.0));
    let boxes = layout.boxes(wrapped, 2..8);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].x, layout.caret(wrapped, 2).x);
    assert_eq!((boxes[1].x, boxes[1].y), (0.0, c_w.y));
    assert!((boxes[1].width - layout.caret(wrapped, 8).x).abs() < 0.01);
    // A selected empty line can be seen, a caret selects nothing.
    let blank = empty_engine.text_layout("a\n\nb", &style, &[], None);
    assert_eq!(blank.boxes("a\n\nb", 0..4).len(), 3);
    assert_eq!(blank.boxes("a\n\nb", 1..1), []);
    // A selection across a change of direction is two boxes.
    let mixed = "abc שלום def";
    let layout = empty_engine.text_layout(mixed, &style, &[], None);
    assert_eq!(layout.boxes(mixed, 2..8).len(), 2);
    assert_eq!(layout.boxes(mixed, 0..mixed.len()).len(), 1);
    let rtl = "שלום";
    let rtl_start = empty_engine.caret_rect(rtl, &style, None, 0);
    let rtl_end = empty_engine.caret_rect(rtl, &style, None, rtl.len());
    assert!(rtl_start.x > rtl_end.x);
    let hit_rtl_left = empty_engine.hit_test_offset(rtl, &style, None, -5.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_left.byte_offset, rtl.len());
    assert!(hit_rtl_left.trailing);
    let hit_rtl_right = empty_engine.hit_test_offset(rtl, &style, None, 500.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_right.byte_offset, 0);
    assert!(!hit_rtl_right.trailing);
}

#[test]
fn set_locale_clears_caches_and_stays_consistent_under_concurrent_measure() {
    let eng = Arc::new(CosmicTextEngine::new_with_locale("zh-CN"));
    if !eng.has_system_fonts() {
        return;
    }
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
    for h in handles {
        h.join().unwrap();
    }
    assert!(eng.has_system_fonts() && eng.loaded_font_count() > 0);
}

/// Builds a compact, spec-compliant TrueType font in memory supporting printable ASCII
/// (`U+0020..=U+007E`) and Hebrew (`U+05D0..=U+05EA`) with deterministic metrics (1000 UPM,
/// 600-unit advance for glyphs, 300-unit space).
pub(crate) fn build_minimal_test_ttf(
    family: &str,
    weight: u16,
    italic: bool,
    monospaced: bool,
) -> Vec<u8> {
    const NUM_GLYPHS: u16 = 123;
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

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[36..38].copy_from_slice(&0i16.to_be_bytes());
    head[38..40].copy_from_slice(&(-200i16).to_be_bytes());
    head[40..42].copy_from_slice(&600i16.to_be_bytes());
    head[42..44].copy_from_slice(&800i16.to_be_bytes());
    let mac_style = u16::from(weight >= 600) | (u16::from(italic) << 1);
    head[44..46].copy_from_slice(&mac_style.to_be_bytes());
    head[46..48].copy_from_slice(&8u16.to_be_bytes());

    let mut hhea = Vec::with_capacity(36);
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 800);
    push_i16(&mut hhea, -200);
    push_i16(&mut hhea, 0);
    push_u16(&mut hhea, 600);
    hhea.extend_from_slice(&[0u8; 22]);
    push_u16(&mut hhea, NUM_GLYPHS);

    let mut maxp = Vec::with_capacity(32);
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, NUM_GLYPHS);
    push_u16(&mut maxp, 4);
    push_u16(&mut maxp, 1);
    maxp.resize(32, 0);

    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[2..4].copy_from_slice(&600i16.to_be_bytes());
    os2[4..6].copy_from_slice(&weight.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    let fs_sel: u16 = match (weight >= 600, italic) {
        (true, true) => 0x0021,
        (true, false) => 0x0020,
        (false, true) => 0x0001,
        (false, false) => 0x0040,
    };
    os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());
    os2[64..66].copy_from_slice(&0x0020u16.to_be_bytes());
    os2[66..68].copy_from_slice(&0x05EAu16.to_be_bytes());
    os2[68..70].copy_from_slice(&800i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes());
    os2[74..76].copy_from_slice(&800u16.to_be_bytes());
    os2[76..78].copy_from_slice(&200u16.to_be_bytes());
    os2[86..88].copy_from_slice(&500i16.to_be_bytes());
    os2[88..90].copy_from_slice(&700i16.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(NUM_GLYPHS) * 4);
    for gid in 0..NUM_GLYPHS {
        push_u16(&mut hmtx, if gid == 1 && !monospaced { 300 } else { 600 });
        push_i16(&mut hmtx, 0);
    }

    let mut fmt4 = Vec::new();
    let seg_count = 3u16;
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 16 + seg_count * 8);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, seg_count * 2);
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 1);
    push_u16(&mut fmt4, 2);
    for end in [0x007Eu16, 0x05EAu16, 0xFFFFu16] { push_u16(&mut fmt4, end); }
    push_u16(&mut fmt4, 0);
    for start in [0x0020u16, 0x05D0u16, 0xFFFFu16] { push_u16(&mut fmt4, start); }
    for delta in [1i16 - 0x0020i16, 96i16 - 0x05D0i16, 1i16] { push_i16(&mut fmt4, delta); }
    for _ in 0..seg_count { push_u16(&mut fmt4, 0); }
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&fmt4);

    let mut glyf = Vec::new();
    push_i16(&mut glyf, 1);
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 0); push_i16(&mut glyf, 550); push_i16(&mut glyf, 700);
    push_u16(&mut glyf, 3);
    push_u16(&mut glyf, 0);
    glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 500); push_i16(&mut glyf, 0); push_i16(&mut glyf, -500);
    push_i16(&mut glyf, 0); push_i16(&mut glyf, 0); push_i16(&mut glyf, 700); push_i16(&mut glyf, 0);
    while glyf.len() % 4 != 0 { glyf.push(0); }
    let g_off = (glyf.len() / 2) as u16;
    let mut loca = Vec::with_capacity((usize::from(NUM_GLYPHS) + 1) * 2);
    push_u16(&mut loca, 0);
    for _ in 1..=NUM_GLYPHS { push_u16(&mut loca, g_off); }

    let subfam = match (weight >= 600, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let entries: [(u16, &str); 4] = [(1, family), (2, subfam), (4, family), (6, family)];
    let mut name_strings = Vec::new();
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, entries.len() as u16);
    push_u16(&mut name, 6 + (entries.len() as u16) * 12);
    for (nid, s) in entries {
        let off = name_strings.len() as u16;
        for u in s.encode_utf16() { push_u16(&mut name_strings, u); }
        let len = (name_strings.len() as u16) - off;
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, nid);
        push_u16(&mut name, len);
        push_u16(&mut name, off);
    }
    name.extend_from_slice(&name_strings);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    if monospaced {
        post[12..16].copy_from_slice(&1u32.to_be_bytes());
    }

    let tables: [([u8; 4], Vec<u8>); 10] = [
        (*b"OS/2", os2), (*b"cmap", cmap), (*b"glyf", glyf), (*b"head", head),
        (*b"hhea", hhea), (*b"hmtx", hmtx), (*b"loca", loca), (*b"maxp", maxp),
        (*b"name", name), (*b"post", post),
    ];
    let n = tables.len() as u16;
    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, n);
    push_u16(&mut out, 128);
    push_u16(&mut out, 3);
    push_u16(&mut out, n * 16 - 128);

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
fn styled_ranges_move_everything_behind_them() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    let style = TextStyle::sized(16.0);
    let text = "iiiiii iiii mm";
    let end = |ranges: &[StyledRange]| {
        let layout = engine.text_layout(text, &style, ranges, None);
        layout.caret(text, text.len()).x
    };
    let bold = StyledRange {
        start: 0,
        end: 6,
        font_weight: 700,
        italic: false,
        monospace: false,
    };
    let mono = StyledRange {
        font_weight: 0,
        monospace: true,
        ..bold
    };
    assert!(end(&[bold]) > end(&[]) + 1.0);
    assert!((end(&[mono]) - end(&[])).abs() > 1.0);
    // Ranges that overlap or reach past the text are cut to what is left.
    let far = StyledRange {
        start: 3,
        end: 900,
        ..bold
    };
    assert!(end(&[bold, far]) > end(&[bold]));
    // Wider letters wrap earlier (at which width a line breaks elsewhere depends on the font), and
    // every place in the text keeps its caret.
    let long = "The full price is due within fourteen days of the invoice being received.";
    let bold = StyledRange { end: 60, ..bold };
    let lines = |ranges: &[StyledRange], width: f32| {
        engine
            .text_layout(long, &style, ranges, Some(width))
            .lines
            .iter()
            .map(|l| l.start)
            .collect::<Vec<_>>()
    };
    assert!((120u16..260).step_by(10).any(|w| {
        lines(&[bold], f32::from(w)) != lines(&[], f32::from(w))
    }));
    let layout = engine.text_layout(long, &style, &[bold], Some(180.0));
    for at in 0..=long.len() {
        let caret = layout.caret(long, at);
        let line = layout.line_at(at);
        let hit = layout.hit_line(long, line, caret.x).byte_offset;
        assert_eq!(layout.caret(long, hit), caret, "{at}");
    }
}

#[test]
fn a_weight_the_family_lacks_takes_its_nearest_face_not_another_family() {
    let engine = CosmicTextEngine::shared();
    for family in ["Georgia", "Courier New"] {
        let width = |font_family, font_weight, ranges: &[StyledRange]| {
            let style = TextStyle {
                font_family,
                font_weight,
                ..TextStyle::sized(20.0)
            };
            let text = "Hamburg mwww";
            let layout = engine.text_layout(text, &style, ranges, None);
            (layout.caret(text, text.len()).x * 10.0).round()
        };
        let (regular, bold) = (width(family, 400, &[]), width(family, 700, &[]));
        if regular == width("sans-serif", 400, &[]) {
            continue; // Not installed.
        }
        assert_ne!(bold, width("sans-serif", 700, &[]), "{family}");
        // CSS: from 600 on, a heavier face is looked for first; below 400, a lighter one.
        for (asked, face) in [(300, regular), (450, regular), (500, regular), (600, bold), (800, bold), (900, bold)] {
            assert_eq!(width(family, asked, &[]), face, "{family} {asked}");
        }
        // A word that is bold in part stays in the family.
        let part = StyledRange {
            start: 0,
            end: 9,
            font_weight: 800,
            italic: false,
            monospace: false,
        };
        let mixed = width(family, 400, &[part]);
        assert!(mixed >= regular && mixed <= bold, "{family}: {regular} {mixed} {bold}");
    }
}

/// While the background scan runs, the shared engine holds a few core fonts. An engine made then
/// starts from all of them: nothing would add the others later, and its CJK, Arabic, and emoji text
/// would stay empty boxes.
#[cfg(not(target_os = "macos"))]
#[test]
fn an_engine_made_during_the_font_scan_starts_from_every_system_font() {
    let mut core = cosmic_text::fontdb::Database::new();
    if !crate::fallback::seed_non_macos_core_fonts(&mut core) {
        return;
    }
    let scanning = CosmicTextEngine::from_font_system_inner(
        crate::fallback::make_font_system(String::from("en-US"), core),
        true,
        false,
    );
    let (fonts, complete) = scanning.system_fonts();
    assert!(complete);
    assert_eq!(fonts.len(), crate::fallback::load_full_system_font_db().len());
}
