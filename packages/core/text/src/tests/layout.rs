use std::sync::Arc;

use nativeview_layout::{StyledRange, TextMeasurer, TextStyle};

use super::build_minimal_test_ttf;
use crate::{CosmicFontSource, CosmicTextEngine};

#[test]
fn custom_font_source_loading_and_harfbuzz_metrics_caret_hit_test() {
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

    let zero_style = TextStyle {
        font_size: 0.0,
        ..style
    };
    assert_eq!(empty_engine.measure("Hello", &zero_style, None), (0.0, 0.0));
    assert_eq!(
        empty_engine.measure_metrics("Hello", &zero_style, None),
        nativeview_layout::TextMetrics::default()
    );
    assert_eq!(
        empty_engine.caret_rect("Hello", &zero_style, None, 2),
        nativeview_layout::CaretRect::default()
    );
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
            let hit = empty_engine.hit_test_offset(
                line,
                &style,
                None,
                caret.x + 0.5,
                caret.y + caret.height * 0.5,
            );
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
    let hit_line0_right =
        empty_engine.hit_test_offset(wrapped, &style, Some(72.0), 500.0, c_h.height * 0.5);
    assert!(hit_line0_right.byte_offset <= 6 && hit_line0_right.byte_offset >= 5);
    let hit_line1_right = empty_engine.hit_test_offset(
        wrapped,
        &style,
        Some(72.0),
        500.0,
        c_w.y + c_w.height * 0.5,
    );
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
    assert_eq!(
        empty_engine
            .hit_test_offset(crlf, &style, None, 1.0, c_cd.y + 4.0)
            .byte_offset,
        6
    );
    assert_eq!(
        empty_engine
            .hit_test_offset(crlf, &style, None, 1.0, c_ef.y + 4.0)
            .byte_offset,
        9
    );

    let clamped = TextStyle {
        max_lines: 1,
        ..style
    };
    let m_clamped = empty_engine.measure_metrics("Hello\nWorld", &clamped, None);
    assert_eq!(m_clamped.line_count, 1);
    assert_eq!(
        empty_engine.measure("Hello\nWorld", &clamped, None),
        (m_clamped.width, m_clamped.height)
    );
    assert_eq!(
        empty_engine.caret_rect("Hello\nWorld", &clamped, None, 11),
        empty_engine.caret_rect("Hello\nWorld", &clamped, None, 5)
    );
    assert_eq!(
        empty_engine
            .hit_test_offset("Hello\nWorld", &clamped, None, 500.0, 200.0)
            .byte_offset,
        5
    );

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
    let hit_rtl_left =
        empty_engine.hit_test_offset(rtl, &style, None, -5.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_left.byte_offset, rtl.len());
    assert!(hit_rtl_left.trailing);
    let hit_rtl_right =
        empty_engine.hit_test_offset(rtl, &style, None, 500.0, rtl_start.height * 0.5);
    assert_eq!(hit_rtl_right.byte_offset, 0);
    assert!(!hit_rtl_right.trailing);
}

#[test]
fn styled_ranges_move_everything_behind_them() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    let style = TextStyle::sized(16.0);
    let text = "wwiiww iiii mm";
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
    // The wider i's and narrower w's can cancel in the total width at the font's
    // text optical size. Check the actual monospace advances and the shift of the suffix.
    let plain = engine.text_layout(text, &style, &[], None);
    let mixed = engine.text_layout(text, &style, &[mono], None);
    let mono_style = TextStyle { font_family: "monospace", ..style };
    let prefix = engine.text_layout(&text[..mono.end], &mono_style, &[], None);
    assert!((plain.clusters[0].width - plain.clusters[2].width).abs() > 1.0);
    for (glyph, expected) in mixed.clusters[..mono.end].iter().zip(&prefix.clusters) {
        assert_eq!(glyph.width, expected.width);
        assert_eq!(glyph.width, mixed.clusters[0].width);
    }
    let shift = prefix.caret(&text[..mono.end], mono.end).x - plain.caret(text, mono.end).x;
    for at in mono.end..=text.len() {
        let delta = mixed.caret(text, at).x - plain.caret(text, at).x;
        assert!((delta - shift).abs() < 0.001, "caret {at} moved {delta} instead of {shift}");
    }
    let narrow = StyledRange { start: 7, end: 11, ..mono };
    assert!(end(&[narrow]) > end(&[]) + 1.0);
    // Ranges that overlap or reach past the text are cut to what is left.
    let far = StyledRange {
        start: 3,
        end: 900,
        ..bold
    };
    assert!(end(&[bold, far]) > end(&[bold]));
    // Wider letters wrap earlier, and every place in the text keeps its caret.
    let long = "The full price is due within fourteen days of the invoice being received.";
    let bold = StyledRange { end: 60, ..bold };
    let lines = |ranges: &[StyledRange]| {
        engine
            .text_layout(long, &style, ranges, Some(180.0))
            .lines
            .iter()
            .map(|l| l.start)
            .collect::<Vec<_>>()
    };
    assert_ne!(lines(&[bold]), lines(&[]));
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
        for (asked, face) in [
            (300, regular),
            (450, regular),
            (500, regular),
            (600, bold),
            (800, bold),
            (900, bold),
        ] {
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
        assert!(
            mixed >= regular && mixed <= bold,
            "{family}: {regular} {mixed} {bold}"
        );
    }
}

#[test]
fn narrow_weight_axis_clamps_to_the_nearest_endpoint() {
    let engine = CosmicTextEngine::new_without_system_fonts();
    let font = super::ttf::build_test_ttf("Narrow", 400, false, false, Some((300, 800)));
    assert_eq!(engine.load_font_bytes(font), 1);
    for (weight, expected) in [(0, 400), (100, 300), (600, 600), (900, 800)] {
        let style = TextStyle { font_family: "Narrow", font_weight: weight, ..TextStyle::sized(20.0) };
        engine.with_shaped_text("ab", &style, &[], None, |buffer| {
            let run = buffer.layout_runs().next().unwrap();
            assert_eq!(run.glyphs[0].font_weight.0, expected);
        });
    }
}
