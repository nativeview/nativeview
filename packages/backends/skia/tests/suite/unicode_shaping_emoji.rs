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
use nativeview_backend_skia::text::ShapedRuns;
use nativeview_backend_skia::{
    is_grapheme_boundary, CosmicTextEngine, DisplayList, PaintOp, PixelBuffer, SkiaBackend,
    SkiaCanvasRenderer, TextAlign,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{TextMeasurer, TextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Typography, Visual};
use nativeview_test_support::count_allocs;
use unicode_segmentation::UnicodeSegmentation;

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

fn render_multi_run_paragraph_scene(
    engine: &Arc<CosmicTextEngine>,
    (w, h): (u32, u32),
    runs: &[(&str, Rgba)],
    font_size: f32,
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
        tx.edit::<Typography>(p).font_size(font_size).color(Rgba::BLACK);
        tx.edit::<TextContent>(p).text("");
        let mut child_ids = Vec::with_capacity(runs.len());
        for &(slice, color) in runs {
            let span = tx.create();
            tx.edit::<Typography>(span).font_size(font_size).color(color);
            tx.edit::<TextContent>(span).text(slice);
            child_ids.push(span);
        }
        tx.set_children(p, &child_ids);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::with_text_engine(Arc::clone(engine));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit multi-run paragraph");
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
    let mut runs = ShapedRuns::default();

    for locale in locales {
        let eng = CosmicTextEngine::new_with_locale(locale);
        assert_eq!(eng.locale(), locale);
        assert!(eng.shape_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut runs));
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
    // Explicitly verify BCP-47 & POSIX `.UTF-8` tag normalization (`ja_JP.UTF-8` == `ja`,
    // `zh_TW.UTF-8` == `zh-TW`, `zh_HK.UTF-8` / `yue` == `zh-HK`, `ko_KR.UTF-8` == `ko-KR`).
    for (canonical, variant) in [
        ("ja", "ja-JP"),
        ("ja", "ja_JP.UTF-8"),
        ("zh-TW", "zh_TW.UTF-8"),
        ("zh-HK", "zh_HK.UTF-8"),
        ("zh-HK", "yue"),
        ("ko-KR", "ko_KR.UTF-8"),
    ] {
        let eng_a = CosmicTextEngine::new_with_locale(canonical);
        let eng_b = CosmicTextEngine::new_with_locale(variant);
        let (mut r_a, mut r_b) = (ShapedRuns::default(), ShapedRuns::default());
        eng_a.shape_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_a);
        eng_b.shape_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_b);
        assert_eq!(
            eng_a.face_family_name(r_a.glyphs[0].font_id),
            eng_b.face_family_name(r_b.glyphs[0].font_id),
            "{variant} must resolve the same Han font as {canonical}"
        );
    }

    // Dynamic `set_locale` switches Han fallback without rescanning fontdb and bumps font_epoch.
    let ja_region = CosmicTextEngine::new_with_locale("ja-JP");
    let mut r_a = ShapedRuns::default();
    let mut r_b = ShapedRuns::default();
    ja_region.shape_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_b);
    let dynamic = CosmicTextEngine::new_with_locale("zh-CN");
    let scans_before = CosmicTextEngine::system_font_scan_count();
    let epoch0 = dynamic.font_epoch();
    dynamic.set_locale("zh-CN");
    assert_eq!(dynamic.font_epoch(), epoch0, "setting identical locale must be a no-op");
    dynamic.set_locale("ja-JP");
    assert_eq!(dynamic.font_epoch(), epoch0 + 1);
    assert_eq!(dynamic.locale(), "ja-JP");
    assert_eq!(CosmicTextEngine::system_font_scan_count(), scans_before);
    dynamic.shape_runs(han_sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut r_a);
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

    let mut runs = ShapedRuns::default();
    let renderer = SkiaCanvasRenderer::new();
    for (label, text) in samples {
        assert!(engine.shape_runs(text, 20.0, 400, TextAlign::Left, None, 0.0, &mut runs));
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
    let mut iso_runs = ShapedRuns::default();
    let mut join_runs = ShapedRuns::default();
    engine.shape_runs("ب", 22.0, 400, TextAlign::Left, None, 0.0, &mut iso_runs);
    engine.shape_runs("ببب", 22.0, 400, TextAlign::Left, None, 0.0, &mut join_runs);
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
    //    A font draws the ligature as one glyph or, as Segoe UI does, as two that fit together;
    //    either way neither letter keeps the form it has alone.
    let glyph_ids = |text: &str| {
        let mut runs = ShapedRuns::default();
        engine.shape_runs(text, 22.0, 400, TextAlign::Left, None, 0.0, &mut runs);
        runs.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>()
    };
    let ligature = glyph_ids("لا");
    let alone = [glyph_ids("ل"), glyph_ids("ا")].concat();
    assert!(
        ligature.len() == 1 || ligature.iter().all(|id| !alone.contains(id)),
        "Arabic mandatory lam-alef must ligate: {ligature:?}, the letters alone: {alone:?}"
    );
    assert!(!ligature.contains(&0));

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
    // Hit-test round-trip on RTL ligature `"لا"`: sweep covers all 3 grapheme boundaries {0, 2, 4}.
    let mut la_hits: BTreeSet<usize> = BTreeSet::new();
    for i in 0..=24 {
        let x = -1.0 + ((c0.x + 2.0) * i as f32) / 24.0;
        let hit = engine.hit_test_offset("لا", &style, None, x, 10.0);
        assert!(is_grapheme_boundary("لا", hit.byte_offset));
        la_hits.insert(hit.byte_offset);
    }
    assert_eq!(la_hits, BTreeSet::from([0, 2, 4]), "ligature hit-test must cover all sub-grapheme edges");
    assert_eq!(engine.hit_test_offset("لا", &style, None, c0.x + 2.0, 10.0).byte_offset, 0);
    assert_eq!(engine.hit_test_offset("لا", &style, None, c_end.x - 2.0, 10.0).byte_offset, 4);

    // Pure RTL with harakat combining marks (`"مَرْحَبًا"`): carets move strictly RTL and
    // mid-grapheme byte offsets clamp cleanly to their owning grapheme cluster.
    let harakat = "مَرْحَبًا";
    let mut h_runs = ShapedRuns::default();
    engine.shape_runs(harakat, 22.0, 400, TextAlign::Left, None, 0.0, &mut h_runs);
    assert!(!h_runs.glyphs.is_empty());
    assert!(h_runs.glyphs.iter().all(|g| g.glyph_id != 0));
    let mut h_bounds: Vec<usize> = harakat.grapheme_indices(true).map(|(i, _)| i).collect();
    h_bounds.push(harakat.len());
    let h_carets: Vec<f32> = h_bounds.iter().map(|&b| engine.caret_rect(harakat, &style, None, b).x).collect();
    for w in h_carets.windows(2) {
        assert!(w[0] > w[1] + 0.1, "harakat carets must step strictly RTL: {h_carets:?}");
    }
    // Mid-grapheme offset (byte 2 = fatha inside `"مَ"`) clamps to byte 0 caret.
    assert_eq!(engine.caret_rect(harakat, &style, None, 2), engine.caret_rect(harakat, &style, None, 0));
    let h_width = engine.measure_text(harakat, 22.0, None).0;
    let mut h_hits: BTreeSet<usize> = BTreeSet::new();
    for i in 0..=30 {
        let x = (h_width * i as f32) / 30.0;
        let hit = engine.hit_test_offset(harakat, &style, None, x, 10.0);
        assert!(is_grapheme_boundary(harakat, hit.byte_offset), "harakat hit mid-grapheme at {}", hit.byte_offset);
        h_hits.insert(hit.byte_offset);
    }
    assert!(h_hits.len() >= 4, "harakat hit-test must resolve distinct grapheme clusters, got {h_hits:?}");

    // Mixed LTR + RTL harakat (`"Hello مَرْحَبًا"`): the caret between the runs stays at the end of the
    // base-direction run; inside the Arabic run carets step strictly RTL despite marks.
    let hello_harakat = "Hello مَرْحَبًا";
    let ar_off = "Hello ".len();
    let mut hh_ar_bounds: Vec<usize> = hello_harakat[ar_off..].grapheme_indices(true).map(|(i, _)| ar_off + i).collect();
    hh_ar_bounds.push(hello_harakat.len());
    let hh_carets: Vec<f32> = hh_ar_bounds.iter().map(|&b| engine.caret_rect(hello_harakat, &style, None, b).x).collect();
    let hello_end = engine.caret_rect("Hello ", &style, None, ar_off).x;
    assert!((hh_carets[0] - hello_end).abs() < 0.5, "boundary caret must stay at x={hello_end}: {hh_carets:?}");
    for w in hh_carets[1..].windows(2) {
        assert!(w[0] > w[1] + 0.1, "'Hello مَرْحَبًا' Arabic carets must step RTL without mark collapse: {hh_carets:?}");
    }

    // Mixed LTR + RTL ligated lam-alef WITH combining fatha (`"Hello لَا"`):
    // ligature sub-grapheme interpolation must NOT collapse to 0 width and `shape_single_line`
    // must emit zero duplicate `(byte_start, byte_end)` cluster entries.
    let hello_la = "Hello لَا";
    let la_start = "Hello ".len();
    let la_mid = la_start + "لَ".len();
    let la_end = hello_la.len();
    let hl_c0 = engine.caret_rect(hello_la, &style, None, la_start);
    let hl_cm = engine.caret_rect(hello_la, &style, None, la_mid);
    let hl_ce = engine.caret_rect(hello_la, &style, None, la_end);
    assert!((hl_c0.x - hello_end).abs() < 0.5, "boundary caret must stay at x={hello_end}, got {hl_c0:?}");
    assert!(
        hl_cm.x > hl_ce.x + 0.5,
        "'Hello لَا' ligated caret interpolation collapsed: start={hl_c0:?}, mid={hl_cm:?}, end={hl_ce:?}"
    );
    assert_eq!(engine.caret_rect(hello_la, &style, None, la_start + 2), hl_c0);
    let hl_line = engine.shape_single_line(hello_la, 22.0, 400);
    let unique_spans: BTreeSet<(usize, usize)> = hl_line.clusters.iter().map(|c| (c.byte_start, c.byte_end)).collect();
    assert_eq!(unique_spans.len(), hl_line.clusters.len(), "shape_single_line emitted duplicate clusters: {:?}", hl_line.clusters);

    // RTL + LTR decomposed combining mark (`"مرحبا e\u{0301}"`): mid-grapheme clamps cleanly and
    // trailing caret (`run_edge_x`) preserves base `'e'` width instead of dropping to zero-width mark.
    let rtl_decomp = "مرحبا e\u{0301}";
    let e_start = "مرحبا ".len();
    let e_mid = e_start + 1;
    let e_end = rtl_decomp.len();
    let rd_start = engine.caret_rect(rtl_decomp, &style, None, e_start);
    let rd_mid = engine.caret_rect(rtl_decomp, &style, None, e_mid);
    let rd_end = engine.caret_rect(rtl_decomp, &style, None, e_end);
    assert_eq!(rd_mid, rd_start, "mid-grapheme offset inside e+U+0301 must clamp to grapheme start");
    // `e` starts at x=0, left of the Arabic run: its trailing edge and the boundary caret coincide.
    assert!(rd_end.x > 1.0, "trailing caret on 'مرحبا e\\u{{0301}}' dropped base width: {rd_end:?}");
    assert!((rd_end.x - rd_start.x).abs() < 0.5, "boundary caret must stay at the Arabic run: start={rd_start:?}, end={rd_end:?}");
    let rd_w = engine.measure_text(rtl_decomp, 22.0, None).0;
    for i in 0..=24 {
        let x = -2.0 + ((rd_w + 4.0) * i as f32) / 24.0;
        let hit = engine.hit_test_offset(rtl_decomp, &style, None, x, 10.0);
        assert!(is_grapheme_boundary(rtl_decomp, hit.byte_offset), "rtl_decomp hit mid-grapheme at {}", hit.byte_offset);
    }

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
    let mut runs = ShapedRuns::default();
    // The emoji font of Windows 11 draws the members of a family next to each other, and no flags.
    for (name, emoji) in [
        ("grinning", "😀"),
        ("skin-tone", "👍🏽"),
        ("zwj-family", "👨‍👩‍👧‍👦"),
        ("flag-de", "🇩🇪"),
    ] {
        engine.shape_runs(emoji, 24.0, 400, TextAlign::Left, None, 0.0, &mut runs);
        let whole = match name {
            "zwj-family" if cfg!(windows) => 4,
            "flag-de" if cfg!(windows) => 2,
            _ => 1,
        };
        assert!(
            matches!(runs.glyphs.len(), n if n == 1 || n == whole),
            "{name} ({emoji}) must shape into 1 color emoji glyph, got {}",
            runs.glyphs.len()
        );
        assert_ne!(runs.glyphs[0].glyph_id, 0, "{name} shaped to .notdef");
    }

    // 2. Render mixed Latin + Color Emoji via BOTH `DrawText` (blue fg) and a true multi-run
    //    colored `SceneParagraph` (red leading text + blue emoji run + green trailing text).
    //    Derive all ink x-bands dynamically from the carets before the emoji (portable across OS fonts)
    //    and verify warm RGBA color pixels inside EVERY individual emoji slot.
    let sample = "Hello 😀 👍🏽 👨‍👩‍👧‍👦 🇩🇪 World";
    let mut sample_runs = ShapedRuns::default();
    engine.shape_runs(sample, 24.0, 400, TextAlign::Left, None, 0.0, &mut sample_runs);
    assert!(sample_runs.glyphs.iter().all(|g| g.glyph_id != 0), "{sample:?} shaped to .notdef");
    let layout = engine.text_layout(sample, &TextStyle::sized(24.0), &[], None);
    let emoji_xs = ["😀", "👍🏽", "👨‍👩‍👧‍👦", "🇩🇪"]
        .map(|emoji| layout.caret(sample, sample.find(emoji).expect("emoji of the sample")).x);
    let first_emoji_x = emoji_xs[0];
    let last_emoji_end = emoji_xs[3] + 28.0;

    let blue = ColorRgba::rgb(0, 0, 255);
    let draw_x_off = 8.0f32;
    let draw_buf = render_draw_text(
        &engine,
        (460, 64),
        LayoutRect { x: draw_x_off, y: 8.0, width: 444.0, height: 48.0 },
        sample,
        24.0,
        blue,
        ColorRgba::WHITE,
    );
    let para_buf = render_multi_run_paragraph_scene(
        &engine,
        (460, 64),
        &[
            ("Hello ", Rgba::rgb(220, 0, 0)),
            ("😀 👍🏽 👨‍👩‍👧‍👦 🇩🇪", Rgba::rgb(0, 0, 255)),
            (" World", Rgba::rgb(0, 180, 0)),
        ],
        24.0,
    );

    let count_emoji_px = |buf: &PixelBuffer, x0: u32, x1: u32| -> (usize, usize, BTreeSet<(u8, u8, u8)>) {
        let (mut warm, mut untinted, mut buckets) = (0usize, 0usize, BTreeSet::new());
        for y in 0..64u32 {
            for x in x0.min(460)..x1.min(460) {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                // Pure blue `(0,0,255)` alpha-masked onto white ALWAYS has `b == 255` and `r == g`.
                if r > b.saturating_add(40) && (r > 100 || g > 100) {
                    warm += 1;
                    untinted += 1;
                    buckets.insert((r / 32, g / 32, b / 32));
                } else if b < 220 && (g.abs_diff(r) >= 12 || (r < 200 && g < 200)) {
                    untinted += 1;
                    buckets.insert((r / 32, g / 32, b / 32));
                }
            }
        }
        (warm, untinted, buckets)
    };
    // The first and last column of every run of columns that are not white.
    let inked_columns = |buf: &PixelBuffer| -> Vec<(u32, u32)> {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for x in (0..460u32).filter(|&x| (0..64).any(|y| buf.get_rgb(x, y).unwrap() != (255, 255, 255))) {
            match runs.last_mut() {
                Some(run) if run.1 + 1 == x => run.1 = x,
                _ => runs.push((x, x)),
            }
        }
        runs
    };
    for (path_name, buf, x_off) in [("DrawText", &draw_buf, draw_x_off), ("MultiRunParagraph", &para_buf, 0.0)] {
        let mut all_buckets = BTreeSet::new();
        for (slot_idx, &ex) in emoji_xs.iter().enumerate() {
            if cfg!(windows) && slot_idx == 3 {
                continue; // The letters of the country, in the color of the text.
            }
            let sx0 = (x_off + ex - 2.0).max(0.0) as u32;
            let sx1 = (x_off + ex + 30.0).min(460.0) as u32;
            let (warm_px, untinted_px, buckets) = count_emoji_px(buf, sx0, sx1);
            // `👨‍👩‍👧‍👦` (slot #2) renders as Unicode 15.1 slate-blue silhouettes on macOS 14.4+
            // (`b < 220`, impossible under pure-blue fg alpha-masking); all other slots must have warm RGBA pixels.
            if slot_idx == 2 {
                assert!(
                    untinted_px >= 20,
                    "{path_name}: ZWJ family emoji slot #2 (x={sx0}..{sx1}) missing untinted RGBA pixels ({untinted_px})"
                );
            } else {
                assert!(
                    warm_px >= 8,
                    "{path_name}: emoji slot #{slot_idx} (x={sx0}..{sx1}) missing warm RGBA pixels ({warm_px}); \
                     {untinted_px} untinted, slots at {emoji_xs:?}, inked columns {:?}",
                    inked_columns(buf)
                );
            }
            all_buckets.extend(buckets);
        }
        assert!(all_buckets.len() >= 4, "{path_name}: expected multi-channel emoji shading, got {} buckets", all_buckets.len());
    }
    // Verify DrawText blue alpha-mask tinting on both sides of the emoji run.
    let (mut blue_left, mut blue_right) = (0usize, 0usize);
    let left_end = (draw_x_off + first_emoji_x).max(0.0) as u32;
    let right_start = (draw_x_off + last_emoji_end).min(460.0) as u32;
    for y in 0..64u32 {
        for x in 0..460u32 {
            let (r, g, b) = draw_buf.get_rgb(x, y).unwrap();
            if b > 180 && r < 90 && g < 90 {
                if x < left_end { blue_left += 1; } else if x >= right_start { blue_right += 1; }
            }
        }
    }
    assert!(blue_left >= 30 && blue_right >= 30, "DrawText adjacent blue runs corrupted: left={blue_left}, right={blue_right}");
    // Verify MultiRunParagraph preserves distinct red leading & green trailing run colors around color emoji.
    let (mut red_left, mut green_right) = (0usize, 0usize);
    let p_left_end = first_emoji_x.max(0.0) as u32;
    let p_right_start = last_emoji_end.min(460.0) as u32;
    for y in 0..64u32 {
        for x in 0..p_left_end.min(460) {
            let (r, g, b) = para_buf.get_rgb(x, y).unwrap();
            if r > 160 && g < 90 && b < 90 { red_left += 1; }
        }
        for x in p_right_start..460u32 {
            let (r, g, b) = para_buf.get_rgb(x, y).unwrap();
            if g > 130 && r < 90 && b < 90 { green_right += 1; }
        }
    }
    assert!(red_left >= 25 && green_right >= 25, "MultiRunParagraph run colors corrupted: red_left={red_left}, green_right={green_right}");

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
    engine.shape_runs("Hello 😀 日本語", 24.0, 400, TextAlign::Left, None, 0.0, &mut runs);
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
    // Derive Latin and Emoji x-bands from the caret before the emoji (portable across OS fonts).
    let mixed = "Hello 😀 日本語";
    let layout = engine.text_layout(mixed, &TextStyle::sized(24.0), &[], None);
    let emoji_x = layout.caret(mixed, "Hello ".len()).x;
    let latin_end = (8.0 + emoji_x - 1.0).clamp(12.0, 320.0) as u32;
    let emoji_start = (8.0 + emoji_x - 1.0).clamp(0.0, 319.0) as u32;
    let emoji_end = (8.0 + emoji_x + 30.0).clamp(emoji_start as f32 + 1.0, 320.0) as u32;
    let latin_y = vertical_ink_bounds(&mixed_buf, 8..latin_end, 0..60).expect("latin ink");
    let emoji_y = vertical_ink_bounds(&mixed_buf, emoji_start..emoji_end, 0..60).expect("emoji ink");
    eprintln!("[ink-y] latin={latin_y:?} (x=8..{latin_end}), emoji={emoji_y:?} (x={emoji_start}..{emoji_end}) inside rect y=[12..46]");
    assert!(emoji_y.0 >= 12 && emoji_y.1 < 46, "emoji ink clipped or outside rect: {emoji_y:?}");
    let latin_mid = (latin_y.0 + latin_y.1) as f32 * 0.5;
    let emoji_mid = (emoji_y.0 + emoji_y.1) as f32 * 0.5;
    assert!(
        (latin_mid - emoji_mid).abs() <= 5.0,
        "emoji vertical center ({emoji_mid:.1}) drifted too far from Latin center ({latin_mid:.1})"
    );
}

#[test]
fn custom_binary_ttc_face_index_nonzero_renders_without_os_fallback() {
    // Pack two distinct valid SFNT faces (Regular=400 at index 0, Bold=700 at index 1) into an
    // in-memory `Source::Binary` TTC via `load_font_bytes` and verify `face_index == 1` decodes
    // through SFNT sub-face extraction (`TypefaceBacking::Heap`), never OS `match_family_style`.
    let base = CosmicTextEngine::shared();
    if !base.has_system_fonts() {
        return;
    }
    // Find a system family with distinct static Regular (400) and Bold (700) faces so
    // `face_index == 0` has weight 400 and `face_index == 1` has weight 700 inside our binary TTC.
    let pair = base.with_font_system(|fs| {
        let db = fs.db();
        let read_sfnt = |id: cosmic_text::fontdb::ID| -> Option<Vec<u8>> {
            db.with_face_data(id, |raw, idx| {
                if raw.starts_with(b"ttcf") {
                    nativeview_resources::extract_ttc_face(raw, idx)
                } else {
                    Some(raw.to_vec())
                }
            }).flatten()
        };
        for f400 in db.faces().filter(|f| f.weight.0 == 400 && f.style == cosmic_text::fontdb::Style::Normal) {
            let Some((fam, _)) = f400.families.first() else { continue; };
            let Some(f700) = db.faces().find(|f| {
                f.id != f400.id
                    && f.weight.0 == 700
                    && f.style == cosmic_text::fontdb::Style::Normal
                    && f.families.iter().any(|(n, _)| n == fam)
            }) else { continue; };
            if let (Some(a), Some(b)) = (read_sfnt(f400.id), read_sfnt(f700.id)) {
                return Some((a, b));
            }
        }
        None
    });
    let Some((sfnt0, sfnt1)) = pair else { return; };
    let ttc = pack_two_face_ttc(&sfnt0, &sfnt1);

    let custom = Arc::new(CosmicTextEngine::new_without_system_fonts());
    assert_eq!(custom.load_font_bytes(ttc), 2, "2-face binary TTC must register both sub-faces");

    let mut face1_runs = ShapedRuns::default();
    custom.shape_runs("Hello", 20.0, 700, TextAlign::Left, None, 0.0, &mut face1_runs);
    assert!(!face1_runs.glyphs.is_empty());
    let chosen_index = custom.with_font_system(|fs| fs.db().face(face1_runs.glyphs[0].font_id).map(|f| f.index));
    assert_eq!(chosen_index, Some(1), "weight 700 must select TTC face_index == 1");

    let renderer = SkiaCanvasRenderer::with_text_engine(Arc::clone(&custom));
    assert!(
        renderer.build_cached_text_blob("Hello", 20.0, 700, TextAlign::Left, None, 200.0).is_some(),
        "custom binary TTC face_index == 1 must build a valid Skia TextBlob"
    );
    let stats = renderer.cache_stats();
    assert_eq!(stats.typeface_mmap_entries, 0, "custom Source::Binary TTC must never fall back to OS mmap match");
    assert!(stats.typeface_copied_entries >= 1, "custom Source::Binary TTC must charge Heap backing");
}

fn pack_two_face_ttc(sfnt0: &[u8], sfnt1: &[u8]) -> Vec<u8> {
    let read_u16 = |b: &[u8], o: usize| u16::from_be_bytes([b[o], b[o + 1]]) as usize;
    let read_u32 = |b: &[u8], o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
    let (n0, n1) = (read_u16(sfnt0, 4), read_u16(sfnt1, 4));
    let dir0 = 20usize;
    let dir1 = dir0 + 12 + n0 * 16;
    let mut data_off = dir1 + 12 + n1 * 16;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&2u32.to_be_bytes());
    out.extend_from_slice(&(dir0 as u32).to_be_bytes());
    out.extend_from_slice(&(dir1 as u32).to_be_bytes());
    let mut blobs: Vec<&[u8]> = Vec::with_capacity(n0 + n1);
    for (sfnt, n) in [(sfnt0, n0), (sfnt1, n1)] {
        out.extend_from_slice(&sfnt[..12]);
        for i in 0..n {
            let rec = 12 + i * 16;
            let off = read_u32(sfnt, rec + 8);
            let len = read_u32(sfnt, rec + 12);
            out.extend_from_slice(&sfnt[rec..rec + 8]);
            out.extend_from_slice(&(data_off as u32).to_be_bytes());
            out.extend_from_slice(&(len as u32).to_be_bytes());
            blobs.push(&sfnt[off..off + len]);
            data_off += (len + 3) & !3;
        }
    }
    for blob in blobs {
        out.extend_from_slice(blob);
        out.resize(out.len() + ((4 - (blob.len() & 3)) & 3), 0);
    }
    out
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
