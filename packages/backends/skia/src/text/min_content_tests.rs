//! Min-content probes (`max_width = Some(0.0)`, what Taffy sends for `MinContent`) measure the
//! longest unbreakable segment, as browsers and the other hosts do, so flex layout never shrinks a
//! text box below a word that paint would then break mid-word ("Searc|h").

use nativeview_abi::{
    ByteLen, NodeId, NvStrSlice, NvTextParagraphView, NvTextRun, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_layout::{TextMeasurer, TextStyle};
use nativeview_tables::tables::{OverflowWrap, WordBreak};

use crate::font::BitmapFontTextMeasurer;
use crate::text::CosmicTextEngine;

fn styled(word_break: WordBreak, overflow_wrap: OverflowWrap) -> TextStyle<&'static str> {
    TextStyle { font_size: 13.0, word_break, overflow_wrap, ..TextStyle::default() }
}

fn width(engine: &CosmicTextEngine, text: &str) -> f32 {
    engine.measure(text, &styled(WordBreak::Normal, OverflowWrap::Normal), None).0
}

fn paragraph(text: &str, runs: &[NvTextRun], word_break: WordBreak, overflow_wrap: OverflowWrap) -> NvTextParagraphView {
    NvTextParagraphView {
        max_lines: 0,
        run_count: runs.len() as u32,
        text_align: 0,
        white_space: 0,
        word_break: word_break as u8,
        overflow_wrap: overflow_wrap as u8,
        base_direction: 0,
        flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
        _reserved: 0,
        text: NvStrSlice::from_str(text),
        font_families_slab: NvStrSlice::from_str(""),
        runs: runs.as_ptr(),
        font_settings: std::ptr::null(),
        font_setting_count: 0,
        _pad: 0,
    }
}

fn run(len: usize, font_size: f32) -> NvTextRun {
    NvTextRun {
        text_len: ByteLen(len as u32),
        node_id: NodeId::ROOT,
        color: 0xFF00_00FF,
        font_size,
        font_weight: 400,
        ..NvTextRun::default()
    }
}

#[test]
fn a_single_word_min_content_is_its_full_width() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    let style = styled(WordBreak::Normal, OverflowWrap::Normal);
    let full = engine.measure("Search", &style, None);
    assert!(full.0 > 20.0, "{full:?}");
    assert_eq!(engine.measure("Search", &style, Some(0.0)), full, "one word: min-content == max-content");
    // NaN and negative widths are min-content probes too; +inf is unconstrained.
    for probe in [f32::NAN, -4.0, -0.0] {
        assert_eq!(engine.measure("Search", &style, Some(probe)), full, "probe {probe}");
    }
    assert_eq!(engine.measure("Search", &style, Some(f32::INFINITY)), full);
}

#[test]
fn min_content_is_the_longest_word_with_one_line_per_word() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    let text = "a wide Documentation index";
    let style = styled(WordBreak::Normal, OverflowWrap::Normal);
    let (one_line_w, line_h) = engine.measure("index", &style, None);
    assert!(one_line_w > 0.0);
    let (w, h) = engine.measure(text, &style, Some(0.0));
    assert_eq!(w, width(&engine, "Documentation"), "widest word");
    assert!(h > 3.0 * line_h && h <= 4.0 * line_h, "each word on its own line: {h} vs line {line_h}");
    // `overflow-wrap: break-word` does not shrink min-content (CSS Text 3 §5.5).
    let break_word = styled(WordBreak::Normal, OverflowWrap::BreakWord);
    assert_eq!(engine.measure(text, &break_word, Some(0.0)), (w, h));
    // `break-all` / `anywhere` may break inside words: the widest glyph is far narrower.
    for style in [styled(WordBreak::BreakAll, OverflowWrap::Normal), styled(WordBreak::Normal, OverflowWrap::Anywhere)] {
        let (gw, gh) = engine.measure(text, &style, Some(0.0));
        assert!(gw < w / 3.0 && gh > h, "glyph min-content {gw}x{gh} vs word {w}x{h}");
    }
    // `nowrap` ignores the probe: its min-content is the whole line.
    let nowrap = TextStyle { white_space: nativeview_tables::tables::WhiteSpace::NoWrap, ..style };
    assert_eq!(engine.measure(text, &nowrap, Some(0.0)), engine.measure(text, &nowrap, None));
}

#[test]
fn paragraph_min_content_matches_the_single_run_measure_on_both_paths() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    let text = "Search the docs";
    let single = [run(text.len(), 13.0)];
    let fast = paragraph(text, &single, WordBreak::Normal, OverflowWrap::Normal);
    let expected = engine.measure(text, &styled(WordBreak::Normal, OverflowWrap::Normal), Some(0.0));
    assert_eq!(engine.measure_paragraph_view(&fast, Some(0.0)), expected, "fast single-run path");

    // Two runs take the attributed-paragraph path; same font size, so the same widest word.
    let split = [run(7, 13.0), run(text.len() - 7, 13.0)];
    let multi = paragraph(text, &split, WordBreak::Normal, OverflowWrap::Normal);
    let (mw, mh) = engine.measure_paragraph_view(&multi, Some(0.0));
    assert_eq!(mw, width(&engine, "Search"), "widest word of the multi-run paragraph");
    assert!(mh >= expected.1 - 1.0, "one line per word: {mh} vs {}", expected.1);

    // `anywhere` leaves the single-run fast path and breaks inside words.
    let anywhere = paragraph(text, &single, WordBreak::Normal, OverflowWrap::Anywhere);
    assert!(engine.measure_paragraph_view(&anywhere, Some(0.0)).0 < mw / 2.0);
}

#[test]
fn bitmap_fallback_min_content_is_the_longest_word() {
    let m = BitmapFontTextMeasurer;
    let (word_w, line_h) = m.measure_text("Documentation", 16.0, None);
    assert_eq!(m.measure_text("a wide Documentation\nindex", 16.0, Some(0.0)), (word_w, 4.0 * line_h));
    assert_eq!(m.measure_text("Search", 16.0, Some(0.0)), m.measure_text("Search", 16.0, None));
}
