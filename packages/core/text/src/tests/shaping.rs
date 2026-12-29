use std::sync::Arc;

use crate::cache::{
    layout_text_with_family, line_align_offset_logical, normalize_text_align, TextLayoutParams,
};
use crate::{
    parse_font_weight, BitmapFontTextMeasurer, CosmicTextEngine, ShapedRuns, TextAlign,
};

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
    assert!(
        h_large > h_small * 1.8,
        "h_small={h_small}, h_large={h_large}"
    );
    assert!(
        w_large > w_small * 1.8,
        "w_small={w_small}, w_large={w_large}"
    );
}

#[test]
fn cosmic_engine_wraps_under_max_width_handles_newlines_and_unicode() {
    let engine = CosmicTextEngine::shared();

    let sample = "Native View Engine renders real HarfBuzz shaped proportional typography";
    let (unwrapped_w, unwrapped_h) = engine.measure_text(sample, 16.0, None);
    let (wrapped_w, wrapped_h) = engine.measure_text(sample, 16.0, Some(120.0));
    assert!(
        unwrapped_w > 200.0,
        "expected long line width > 200, got {unwrapped_w}"
    );
    assert!(
        wrapped_w <= 120.0,
        "wrapped width must respect max_width=120, got {wrapped_w}"
    );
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
                assert!(
                    mw.is_finite() && mh.is_finite(),
                    "measure non-finite for fs={fs}, w={w}"
                );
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
        for (idx, (sk, &(sf_id, sg_id, sx, sy))) in shaped_runs
            .glyphs
            .iter()
            .zip(soft_positions.iter())
            .enumerate()
        {
            assert_eq!(
                sk.font_id, sf_id,
                "font_id mismatch at glyph {idx} for {text:?}"
            );
            assert_eq!(
                sk.glyph_id.raw(),
                sg_id,
                "glyph_id mismatch at glyph {idx} for {text:?}"
            );
            assert!(
                (sk.x - sx).abs() <= 1.0 && (sk.y - sy).abs() <= 1.0,
                "position mismatch >1px at glyph {idx} for {text:?}: shaped=({},{}) soft=({sx},{sy})",
                sk.x,
                sk.y
            );
        }
    }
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

#[cfg(target_os = "macos")]
#[test]
fn optical_size_changes_advance_before_line_breaking() {
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_file("/System/Library/Fonts/SFNS.ttf").unwrap();
    let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
    let shape = |size, wrap| {
        let mut out = ShapedRuns::default();
        assert!(engine.shape_runs("……", size, 400, TextAlign::Left, wrap, 0.0, &mut out));
        assert_eq!(out.glyphs.len(), 2);
        out
    };
    let small = shape(12.0, None);
    let large = shape(48.0, None);
    let reduced = large.max_line_width / 4.0;
    assert!(small.max_line_width > reduced + 2.0, "12px {:?}, 48px {:?}", small.max_line_width, large.max_line_width);
    let limit = (small.max_line_width + reduced) * 0.5;
    let wrapped = shape(12.0, Some(limit));
    assert!(wrapped.glyphs[1].y > wrapped.glyphs[0].y);
    assert_eq!(shape(48.0, Some(limit * 4.0)).total_height, large.total_height);
    assert_eq!(engine.shape_single_line("……", 12.0, 400).line_width, small.max_line_width);
}

#[test]
fn static_face_keeps_the_same_advances_and_clusters_at_every_size() {
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_data(super::build_minimal_test_ttf("Fixed", 400, false, false));
    let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
    for size in [12.0, 48.0, 20.25] {
        let mut shaped = ShapedRuns::default();
        assert!(engine.shape_runs("ab", size, 400, TextAlign::Left, None, 0.0, &mut shaped));
        assert_eq!(shaped.glyphs.len(), 2);
        assert_eq!(shaped.glyphs[1].x, size * 0.6);
        assert_eq!(shaped.max_line_width, size * 1.2);
    }
}
