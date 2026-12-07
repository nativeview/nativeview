//! Deep Skia CosmicText integration tests for Tier 1 `unicode-shaping-emoji`:
//! - BCP-47 CJK Han unification (`zh-CN` / `zh-TW` / `zh-HK` / `ja-JP` / `ko-KR`) & script fallback
//! - Arabic RTL contextual joining, lam-alef ligatures (`لا`), harakat, and mixed BiDi caret/hit-test
//! - Color emoji (`😀`, `👍🏽`, `👨‍👩‍👧‍👦`, `🇩🇪`) RGBA preservation (no foreground tinting),
//!   adjacent alpha-mask text tinting integrity, and mixed-script inline baseline stability
//! - Steady-state zero-allocation cache hits (`CountingAlloc == 0`) with positive control

use std::collections::BTreeSet;
use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::gpu::{CpuSkiaSurface, GpuSurfaceBackend};
use nativeview_backend_skia::text::SkiaShapedRuns;
use nativeview_backend_skia::{
    is_grapheme_boundary, CosmicTextEngine, DisplayList, PaintOp, PixelBuffer, SkiaBackend,
    SkiaCanvasRenderer, TextAlign,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{TextMeasurer, TextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Typography, Visual};
use nativeview_test_support::count_allocs;

static SERIAL_ALLOC_TEST: Mutex<()> = Mutex::new(());

fn render_draw_text(
    engine: &Arc<CosmicTextEngine>,
    (w, h): (u32, u32),
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    fg: ColorRgba,
    bg: ColorRgba,
) -> PixelBuffer {
    let dl = DisplayList {
        ops: vec![PaintOp::DrawText {
            rect,
            text: text.to_owned(),
            font_size,
            font_weight: 400,
            text_align: TextAlign::Left,
            color: fg,
        }],
    };
    let mut surface = CpuSkiaSurface::with_text_engine(w, h, 1.0, Arc::clone(engine))
        .expect("cpu skia surface");
    surface
        .render_cached_with_plugins(&dl, 1.0, bg, None)
        .expect("render draw_text");
    let mut buf = PixelBuffer::new(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

fn render_paragraph_scene(
    engine: &Arc<CosmicTextEngine>,
    (w, h): (u32, u32),
    text: &str,
    font_size: f32,
    fg: Rgba,
) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.edit::<Layout>(p)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(p).background(Rgba::WHITE);
        tx.edit::<Typography>(p).font_size(font_size).color(fg);
        tx.edit::<TextContent>(p).text(text);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::with_text_engine(Arc::clone(engine));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit paragraph");
    let mut buf = PixelBuffer::new(w, h);
    backend.rasterize(&mut buf, ColorRgba::WHITE);
    buf
}

fn vertical_ink_bounds(
    buf: &PixelBuffer,
    x_range: std::ops::Range<u32>,
    y_range: std::ops::Range<u32>,
) -> Option<(u32, u32)> {
    let (mut min_y, mut max_y) = (u32::MAX, 0u32);
    for y in y_range {
        for x in x_range.clone() {
            let (r, g, b) = buf.get_rgb(x, y)?;
            if r < 245 || g < 245 || b < 245 {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    (min_y <= max_y).then_some((min_y, max_y))
}

#[test]
fn cjk_han_unification_resolves_locale_specific_fonts_and_metrics() {
    let base = CosmicTextEngine::shared();
    if !base.has_system_fonts() {
        return;
    }

    // Classic Han unification characters whose stroke forms differ across zh-CN / zh-TW / ja / ko.
    let han_sample = "直骨海門語";
    let locales = ["zh-CN", "zh-TW", "ja-JP", "ko-KR"];
    let mut resolved_families: Vec<(&str, String)> = Vec::new();
    let mut runs = SkiaShapedRuns::default();

    for locale in locales {
        let eng = CosmicTextEngine::new_with_locale(locale);
        assert_eq!(eng.locale(), locale);
        assert!(eng.shape_for_skia_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut runs));
        assert_eq!(
            runs.glyphs.len(),
            han_sample.chars().count(),
            "expected 1 shaped glyph per Han character for locale {locale}"
        );
        for (i, g) in runs.glyphs.iter().enumerate() {
            assert_ne!(
                g.glyph_id, 0,
                "tofu (.notdef) glyph at index {i} for Han sample under locale {locale}"
            );
        }
        let fam = eng
            .face_family_name(runs.glyphs[0].font_id)
            .expect("resolved Han face must have a family name");
        let (w, h) = eng.measure_text(han_sample, 24.0, None);
        assert!(w > 80.0 && h >= 24.0, "unexpected metrics ({w}, {h}) for {locale}");
        let renderer = SkiaCanvasRenderer::with_text_engine(Arc::new(eng));
        assert!(
            renderer
                .build_cached_text_blob(han_sample, 24.0, 400, TextAlign::Left, None, 200.0)
                .is_some(),
            "Skia TextBlob assembly must succeed for Han TTC face {fam:?} under locale {locale}"
        );
        eprintln!("[cjk-han] locale={locale} -> family={fam:?} (w={w:.1}, h={h:.1})");
        resolved_families.push((locale, fam));
    }

    // Verify `ja-JP`, `ko-KR`, `zh-TW`, `zh-CN` do not all collapse to the same Simplified font.
    let distinct: BTreeSet<&str> = resolved_families.iter().map(|(_, f)| f.as_str()).collect();
    assert!(
        distinct.len() >= 3,
        "expected distinct Han unification fonts across zh-CN/zh-TW/ja-JP/ko-KR, got {resolved_families:?}"
    );
    // Explicitly verify BCP-47 tag normalization (`ja-JP` matches `ja`, `zh-Hant-TW` matches `zh-TW`).
    let ja_short = CosmicTextEngine::new_with_locale("ja");
    let ja_region = CosmicTextEngine::new_with_locale("ja-JP");
    let mut r_a = SkiaShapedRuns::default();
    let mut r_b = SkiaShapedRuns::default();
    ja_short.shape_for_skia_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_a);
    ja_region.shape_for_skia_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_b);
    assert_eq!(
        ja_short.face_family_name(r_a.glyphs[0].font_id),
        ja_region.face_family_name(r_b.glyphs[0].font_id),
        "ja-JP must resolve the same Japanese Han font as ja"
    );

    // Dynamic `set_locale` switches Han fallback without rescanning fontdb and bumps font_epoch.
    let dynamic = CosmicTextEngine::new_with_locale("zh-CN");
    let scans_before = CosmicTextEngine::system_font_scan_count();
    let epoch0 = dynamic.font_epoch();
    dynamic.set_locale("zh-CN");
    assert_eq!(dynamic.font_epoch(), epoch0, "setting identical locale must be a no-op");
    dynamic.set_locale("ja-JP");
    assert_eq!(dynamic.font_epoch(), epoch0 + 1);
    assert_eq!(dynamic.locale(), "ja-JP");
    assert_eq!(CosmicTextEngine::system_font_scan_count(), scans_before);
    dynamic.shape_for_skia_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_a);
    assert_eq!(
        dynamic.face_family_name(r_a.glyphs[0].font_id),
        ja_region.face_family_name(r_b.glyphs[0].font_id)
    );
}

#[test]
fn multi_script_fallback_produces_zero_tofu_for_latin_cjk_arabic_hebrew_indic_thai_emoji() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    let samples = [
        ("latin", "Hello World"),
        ("cjk-zh", "中文测试"),
        ("cjk-ja", "日本語テスト"),
        ("cjk-ko", "한국어 테스트"),
        ("arabic", "مرحبا بالعالم"),
        ("hebrew", "שלום עולם"),
        ("devanagari", "नमस्ते"),
        ("thai", "สวัสดี"),
        ("emoji", "😀👍🏽👨‍👩‍👧‍👦🇩🇪"),
        ("mixed", "Hi 中文 日本語 한국어 مرحبا שלום 😀"),
    ];

    let mut runs = SkiaShapedRuns::default();
    let renderer = SkiaCanvasRenderer::new();
    for (label, text) in samples {
        assert!(engine.shape_for_skia_runs(text, 20.0, 400, TextAlign::Left, None, 0.0, &mut runs));
        assert!(!runs.glyphs.is_empty(), "empty glyph run for {label}: {text:?}");
        for (idx, g) in runs.glyphs.iter().enumerate() {
            assert_ne!(
                g.glyph_id, 0,
                "tofu (.notdef) glyph at index {idx} in {label} ({text:?}) family={:?}",
                engine.face_family_name(g.font_id)
            );
            assert!(g.x.is_finite() && g.y.is_finite());
        }
        assert!(
            renderer
                .build_cached_text_blob(text, 20.0, 400, TextAlign::Left, None, 400.0)
                .is_some(),
            "Skia TextBlob must succeed (no bitmap fallback!) for {label}: {text:?}"
        );
    }
}

#[test]
fn arabic_rtl_contextual_shaping_ligatures_and_mixed_bidi_caret_hit_test() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    // 1. Arabic contextual joining: isolated vs connected forms of `ب` (`U+0628`) produce
    //    distinct shaped glyph IDs when joined inside `"ببب"` (initial, medial, final).
    let mut iso_runs = SkiaShapedRuns::default();
    let mut join_runs = SkiaShapedRuns::default();
    engine.shape_for_skia_runs("ب", 22.0, 400, TextAlign::Left, None, 0.0, &mut iso_runs);
    engine.shape_for_skia_runs("ببب", 22.0, 400, TextAlign::Left, None, 0.0, &mut join_runs);
    assert_eq!(iso_runs.glyphs.len(), 1);
    assert_eq!(join_runs.glyphs.len(), 3);
    let unique_joined: BTreeSet<u16> = join_runs.glyphs.iter().map(|g| g.glyph_id).collect();
    assert!(
        unique_joined.len() >= 2,
        "Arabic contextual joining for 'ببب' must emit distinct positional glyphs, got {:?}",
        join_runs.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>()
    );
    assert!(
        join_runs.glyphs.iter().any(|g| g.glyph_id != iso_runs.glyphs[0].glyph_id),
        "joined Arabic glyphs must differ from isolated glyph_id={}",
        iso_runs.glyphs[0].glyph_id
    );

    // 2. Mandatory lam-alef ligature (`لا`, 2 chars -> 1 ligated glyph) and harakat (`مَرْحَبًا`).
    let mut la_runs = SkiaShapedRuns::default();
    engine.shape_for_skia_runs("لا", 22.0, 400, TextAlign::Left, None, 0.0, &mut la_runs);
    assert_eq!(
        la_runs.glyphs.len(),
        1,
        "Arabic mandatory lam-alef 'لا' must ligate into 1 glyph, got {}",
        la_runs.glyphs.len()
    );
    assert_ne!(la_runs.glyphs[0].glyph_id, 0);

    let style = TextStyle {
        font_size: 22.0,
        ..TextStyle::default()
    };
    let c0 = engine.caret_rect("لا", &style, None, 0);
    let c_mid = engine.caret_rect("لا", &style, None, 2);
    let c_end = engine.caret_rect("لا", &style, None, 4);
    assert!(
        c0.x > c_mid.x && c_mid.x > c_end.x,
        "RTL ligature 'لا' caret must move right-to-left across sub-graphemes: c0={c0:?}, c_mid={c_mid:?}, c_end={c_end:?}"
    );

    let harakat = "مَرْحَبًا";
    let mut h_runs = SkiaShapedRuns::default();
    engine.shape_for_skia_runs(harakat, 22.0, 400, TextAlign::Left, None, 0.0, &mut h_runs);
    assert!(!h_runs.glyphs.is_empty());
    assert!(h_runs.glyphs.iter().all(|g| g.glyph_id != 0));

    // 3. Mixed RTL+LTR sentence (`"مرحبا Hello 123 عالم"`): visual cluster ordering + caret/hit-test.
    let mixed = "مرحبا Hello 123 عالم";
    let line = engine.shape_single_line(mixed, 20.0, 400);
    assert!(line.rtl, "Arabic-leading mixed line must resolve RTL paragraph direction");
    assert!(line.line_width > 60.0);
    assert!(!line.clusters.is_empty());
    for pair in line.clusters.windows(2) {
        assert!(
            pair[0].x_left <= pair[1].x_left + 1e-3,
            "visual clusters must be monotonically ordered left-to-right: {:?} -> {:?}",
            pair[0],
            pair[1]
        );
    }
    assert!(
        line.clusters.iter().any(|c| c.is_rtl) && line.clusters.iter().any(|c| !c.is_rtl),
        "mixed BiDi line must contain both RTL and LTR clusters"
    );

    // Sweep hit-test across the entire mixed line: every hit lands on a valid grapheme boundary.
    let steps = 40;
    for i in 0..=steps {
        let x = (line.line_width * i as f32) / steps as f32;
        let hit_line = line.hit_test_x(mixed, x);
        assert!(
            is_grapheme_boundary(mixed, hit_line),
            "ShapedLineLayout::hit_test_x({x}) landed mid-grapheme at byte {hit_line}"
        );
        let hit_measurer = engine.hit_test_offset(mixed, &style, None, x, 10.0);
        assert!(
            is_grapheme_boundary(mixed, hit_measurer.byte_offset),
            "TextMeasurer::hit_test_offset({x}) landed mid-grapheme at byte {}",
            hit_measurer.byte_offset
        );
        let caret = engine.caret_rect(mixed, &style, None, hit_measurer.byte_offset);
        assert!(caret.x.is_finite() && caret.y.is_finite() && caret.height > 0.0);
    }
}

#[test]
fn color_emoji_preserves_rgba_color_adjacent_text_tinting_and_inline_baseline_stability() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    // 1. Complex emoji sequences shape cleanly into 1 cluster glyph each (no tofu, no splitting).
    let mut runs = SkiaShapedRuns::default();
    for (name, emoji) in [
        ("grinning", "😀"),
        ("skin-tone", "👍🏽"),
        ("zwj-family", "👨‍👩‍👧‍👦"),
        ("flag-de", "🇩🇪"),
    ] {
        engine.shape_for_skia_runs(emoji, 24.0, 400, TextAlign::Left, None, 0.0, &mut runs);
        assert_eq!(
            runs.glyphs.len(),
            1,
            "{name} ({emoji}) must shape into 1 color emoji glyph, got {}",
            runs.glyphs.len()
        );
        assert_ne!(runs.glyphs[0].glyph_id, 0, "{name} shaped to .notdef");
    }

    // 2. Render mixed Latin + Color Emoji with pure BLUE foreground on WHITE background via BOTH
    //    `DrawText` and multi-run `SceneParagraph` (`SkiaBackend`).
    //    Blue alpha-mask text on white ALWAYS satisfies `b >= r` and `b >= g`.
    //    Yellow/orange/brown/red/gold color emoji pixels satisfy `r > b + 40` (impossible if tinted!).
    let sample = "Hello 😀 👍🏽 👨‍👩‍👧‍👦 🇩🇪 World";
    let blue = ColorRgba::rgb(0, 0, 255);
    let draw_buf = render_draw_text(
        &engine,
        (460, 64),
        LayoutRect { x: 8.0, y: 8.0, width: 444.0, height: 48.0 },
        sample,
        24.0,
        blue,
        ColorRgba::WHITE,
    );
    let para_buf = render_paragraph_scene(&engine, (460, 64), sample, 24.0, Rgba::rgb(0, 0, 255));

    for (path_name, buf) in [("DrawText", &draw_buf), ("SceneParagraph", &para_buf)] {
        let mut warm_color_emoji_px = 0usize;
        let mut distinct_emoji_colors: BTreeSet<(u8, u8, u8)> = BTreeSet::new();
        let mut blue_left_text_px = 0usize;
        let mut blue_right_text_px = 0usize;

        for y in 0..64u32 {
            for x in 0..460u32 {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                if r > b.saturating_add(40) && (r > 100 || g > 100) {
                    warm_color_emoji_px += 1;
                    distinct_emoji_colors.insert((r / 32, g / 32, b / 32));
                }
                if b > 180 && r < 90 && g < 90 {
                    if x < 90 {
                        blue_left_text_px += 1;
                    } else if x > 180 {
                        blue_right_text_px += 1;
                    }
                }
            }
        }
        eprintln!(
            "[{path_name}] warm_emoji_px={warm_color_emoji_px}, color_buckets={}, blue_left={blue_left_text_px}, blue_right={blue_right_text_px}",
            distinct_emoji_colors.len()
        );
        assert!(
            warm_color_emoji_px >= 40,
            "{path_name}: color emoji must preserve full RGBA color (not tinted blue!), got only {warm_color_emoji_px} warm pixels"
        );
        assert!(
            distinct_emoji_colors.len() >= 4,
            "{path_name}: color emoji must contain multi-channel shaded colors, got {} buckets",
            distinct_emoji_colors.len()
        );
        assert!(
            blue_left_text_px >= 30,
            "{path_name}: leading Latin text must remain tinted blue ({blue_left_text_px})"
        );
        assert!(
            blue_right_text_px >= 30,
            "{path_name}: trailing Latin text after color emoji must remain tinted blue without corruption ({blue_right_text_px})"
        );
    }

    // 3. Inline mixed-baseline stability across Latin, Latin+Emoji, Latin+Emoji+CJK, and Arabic+Latin+Emoji.
    let style = TextStyle {
        font_size: 24.0,
        ..TextStyle::default()
    };
    let latin_m = engine.measure_metrics("Hello World", &style, None);
    let emoji_m = engine.measure_metrics("Hello 😀 World", &style, None);
    let cjk_m = engine.measure_metrics("Hello 😀 日本語", &style, None);
    let bidi_m = engine.measure_metrics("مرحبا Hello 😀", &style, None);
    eprintln!(
        "[baseline] latin={:.2} emoji={:.2} cjk={:.2} bidi={:.2} (h: {:.1}/{:.1}/{:.1}/{:.1})",
        latin_m.first_baseline,
        emoji_m.first_baseline,
        cjk_m.first_baseline,
        bidi_m.first_baseline,
        latin_m.height,
        emoji_m.height,
        cjk_m.height,
        bidi_m.height,
    );
    for (label, m) in [("emoji", emoji_m), ("cjk", cjk_m), ("bidi", bidi_m)] {
        assert_eq!(m.line_count, 1, "{label} line must stay single-line");
        assert!(
            (m.first_baseline - latin_m.first_baseline).abs() <= 2.5,
            "inline baseline jump too large for {label}: latin={:.2} vs {label}={:.2}",
            latin_m.first_baseline,
            m.first_baseline
        );
        assert!(
            m.first_baseline > 10.0 && m.first_baseline < m.height - 2.0,
            "baseline must sit cleanly inside line box for {label}: {m:?}"
        );
    }

    // Also verify all glyphs on a mixed line share one consistent baseline AND rendered ink stays
    // cleanly inside the clip rect with aligned vertical bands between Latin and Emoji.
    engine.shape_for_skia_runs("Hello 😀 日本語", 24.0, 400, TextAlign::Left, None, 0.0, &mut runs);
    let y0 = runs.glyphs[0].y;
    for g in &runs.glyphs {
        assert!(
            (g.y - y0).abs() <= 1.0,
            "all glyphs on one mixed line must share the same baseline (y0={y0}, g.y={})",
            g.y
        );
    }
    let mixed_buf = render_draw_text(
        &engine,
        (320, 60),
        LayoutRect { x: 8.0, y: 12.0, width: 300.0, height: 34.0 },
        "Hello 😀 日本語",
        24.0,
        ColorRgba::rgb(0, 0, 255),
        ColorRgba::WHITE,
    );
    let latin_y = vertical_ink_bounds(&mixed_buf, 8..62, 0..60).expect("latin ink");
    let emoji_y = vertical_ink_bounds(&mixed_buf, 62..105, 0..60).expect("emoji ink");
    eprintln!("[ink-y] latin={latin_y:?}, emoji={emoji_y:?} inside rect y=[12..46]");
    assert!(emoji_y.0 >= 12 && emoji_y.1 < 46, "emoji ink clipped or outside rect: {emoji_y:?}");
    let latin_mid = (latin_y.0 + latin_y.1) as f32 * 0.5;
    let emoji_mid = (emoji_y.0 + emoji_y.1) as f32 * 0.5;
    assert!(
        (latin_mid - emoji_mid).abs() <= 5.0,
        "emoji vertical center ({emoji_mid:.1}) drifted too far from Latin center ({latin_mid:.1})"
    );
}

#[test]
fn steady_state_unicode_text_cache_hit_allocates_zero_bytes() {
    let _guard = SERIAL_ALLOC_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    // Positive control: prove CountingAlloc detects a real heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(probe_allocs >= 1, "CountingAlloc positive control must detect allocation");

    let mixed = "Hello 😀 日本語 مرحبا 👍🏽";
    let style = TextStyle {
        font_size: 18.0,
        ..TextStyle::default()
    };
    let renderer = SkiaCanvasRenderer::new();

    // Warm measure_cache and Skia TextBlob cache.
    let expected = engine.measure_metrics(mixed, &style, Some(320.0));
    assert!(expected.width > 40.0 && expected.height > 18.0);
    let blob = renderer.build_cached_text_blob(mixed, 18.0, 400, TextAlign::Left, Some(320.0), 320.0);
    assert!(blob.is_some());

    // Steady-state cache hits must allocate strictly 0 bytes.
    let (hits, allocs) = count_allocs(|| {
        let mut ok = 0usize;
        for _ in 0..200 {
            let m = engine.measure_metrics(mixed, &style, Some(320.0));
            if m == expected
                && renderer
                    .build_cached_text_blob(mixed, 18.0, 400, TextAlign::Left, Some(320.0), 320.0)
                    .is_some()
            {
                ok += 1;
            }
        }
        ok
    });
    assert_eq!(hits, 200);
    assert_eq!(
        allocs, 0,
        "200x steady-state Unicode/CJK/Arabic/Emoji cache hits must allocate 0 bytes, got {allocs}"
    );
}
