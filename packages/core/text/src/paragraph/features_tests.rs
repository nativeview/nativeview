//! OpenType features and core-resolved baseline shifts reach the cosmic-text shaper: `tnum`
//! equalizes digit advances (measurement and painting agree), and `baseline_shift` moves glyphs
//! without changing the line box.

use nativeview_abi::{
    ArenaOffset, ByteLen, NodeId, NvFontSetting, NvParagraphSpan, NvStrSlice, NvTextParagraphView,
    NvTextRun, ParagraphRunCount, ParagraphRunIndex, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_compositor::SceneParagraph;
use nativeview_tables::font_settings::FontTag;

use super::ShapedParagraph;
use crate::CosmicTextEngine;

const TNUM: NvFontSetting = NvFontSetting { tag: u32::from_be_bytes(*b"tnum"), value: 1.0 };

/// An engine over San Francisco only (proportional digits by default), plus its family name.
fn sf_engine() -> Option<(CosmicTextEngine, String)> {
    let bytes = std::fs::read("/System/Library/Fonts/SFNS.ttf").ok()?;
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_data(bytes);
    let family = db.faces().next()?.families.first()?.0.clone();
    Some((CosmicTextEngine::with_locale_and_db("en-US", db), family))
}

fn run(text: &str, family: &str, size: f32, settings: &[NvFontSetting]) -> NvTextRun {
    NvTextRun {
        text_len: ByteLen(text.len() as u32),
        node_id: NodeId::ROOT,
        color: 0xFF00_00FF,
        font_size: size,
        font_family_len: ByteLen(family.len() as u32),
        font_weight: 400,
        font_feat_len: settings.len() as u16,
        ..NvTextRun::default()
    }
}

fn para(text: &str, family: &str, runs: Vec<NvTextRun>, settings: &[NvFontSetting]) -> SceneParagraph {
    SceneParagraph {
        span: NvParagraphSpan {
            owner_node_id: NodeId::ROOT,
            text_off: ArenaOffset::ZERO,
            text_len: ByteLen(text.len() as u32),
            full_text_off: ArenaOffset::ZERO,
            full_text_len: ByteLen(text.len() as u32),
            run_off: ParagraphRunIndex::ZERO,
            run_len: ParagraphRunCount(runs.len() as u32),
            flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            ..NvParagraphSpan::default()
        },
        runs,
        text: text.to_owned(),
        families: family.to_owned(),
        font_settings: settings.to_vec(),
        ..SceneParagraph::default()
    }
}

fn span(engine: &CosmicTextEngine, p: &SceneParagraph) -> f32 {
    let mut out = ShapedParagraph::default();
    assert!(engine.shape_paragraph(p, 1000.0, &mut out));
    out.glyphs.last().unwrap().x - out.glyphs.first().unwrap().x
}

fn measure(
    engine: &CosmicTextEngine,
    text: &str,
    r: &NvTextRun,
    family: &str,
    settings: &[NvFontSetting],
) -> f32 {
    let view = NvTextParagraphView {
        max_lines: 0,
        run_count: 1,
        text_align: 0,
        white_space: 0,
        word_break: 0,
        overflow_wrap: 0,
        base_direction: 0,
        flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
        text_wrap: 0,
        _reserved: 0,
        text: NvStrSlice::from_str(text),
        font_families_slab: NvStrSlice::from_str(family),
        runs: r,
        font_settings: settings.as_ptr(),
        font_setting_count: settings.len() as u32,
        _pad: 0,
    };
    engine.measure_paragraph_view(&view, None).0
}

#[test]
fn tabular_figures_equalize_digit_advances_in_measure_and_paint() {
    let Some((engine, family)) = sf_engine() else { return };
    let digits = ["1111111111", "0000000000", "8181818181"];
    let width = |settings: &[NvFontSetting], text: &str| {
        let r = run(text, &family, 40.0, settings);
        (
            measure(&engine, text, &r, &family, settings),
            span(&engine, &para(text, &family, vec![r], settings)),
        )
    };
    let proportional: Vec<_> = digits.iter().map(|t| width(&[], t)).collect();
    let tabular: Vec<_> = digits.iter().map(|t| width(&[TNUM], t)).collect();
    assert!(
        (proportional[0].1 - proportional[1].1).abs() > 4.0,
        "SF digits are proportional by default: {proportional:?}"
    );
    for (measured, painted) in &tabular {
        assert!((painted - tabular[0].1).abs() < 0.01, "tnum glyph spans must match: {tabular:?}");
        assert!((measured - tabular[0].0).abs() < 0.01, "tnum measured widths must match: {tabular:?}");
    }
    assert_eq!(FontTag::TNUM.to_be_u32(), TNUM.tag);
}

#[test]
fn baseline_shift_raises_and_lowers_glyphs_without_moving_the_line() {
    let Some((engine, family)) = sf_engine() else { return };
    let text = "2x2";
    let glyph_ys = |shift: f32| {
        let mut runs = vec![
            run("2", &family, 20.0, &[]),
            run("x", &family, 20.0, &[]),
            run("2", &family, 12.0, &[]),
        ];
        runs[1].text_off = ArenaOffset(1);
        runs[1].text_len = ByteLen(1);
        runs[2].text_off = ArenaOffset(2);
        runs[2].text_len = ByteLen(1);
        runs[2].baseline_shift = shift;
        let mut out = ShapedParagraph::default();
        assert!(engine.shape_paragraph(&para(text, &family, runs, &[]), 1000.0, &mut out));
        out.glyphs.iter().map(|g| g.y).collect::<Vec<_>>()
    };
    let flat = glyph_ys(0.0);
    let sup = glyph_ys(6.0);
    let sub = glyph_ys(-3.0);
    assert_eq!(flat[..2], sup[..2], "unshifted runs keep their baseline");
    assert!((flat[2] - sup[2] - 6.0).abs() < 0.01, "super rises by its shift: {flat:?} {sup:?}");
    assert!((sub[2] - flat[2] - 3.0).abs() < 0.01, "sub drops by its shift: {flat:?} {sub:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn optical_size_override_changes_kerning_wrap_and_hit_geometry_together() {
    let (engine, family) = sf_engine().unwrap();
    let paragraph = |size, optical: Option<f32>| {
        let settings = optical.map(|value| NvFontSetting { tag: FontTag::OPSZ.to_be_u32(), value });
        let mut r = run("AV……", &family, size, &[]);
        r.font_var_len = settings.as_slice().len() as u16;
        para("AV……", &family, vec![r], settings.as_slice())
    };
    let small = paragraph(12.0, None);
    let pinned = paragraph(12.0, Some(48.0));
    let large = paragraph(48.0, None);
    let left = |p| engine.paragraph_text_layout(p, 1000.0).clusters;
    let (small_runs, pinned_runs, large_runs) = (left(&small), left(&pinned), left(&large));
    assert_eq!(pinned_runs.len(), 4);
    for (a, b) in pinned_runs.iter().zip(&large_runs) {
        assert_eq!((a.x * 4.0, a.width * 4.0), (b.x, b.width));
    }
    let right = |g: &nativeview_layout::TextCluster| g.x + g.width;
    let sw = right(small_runs.last().unwrap());
    let pw = right(pinned_runs.last().unwrap());
    assert!(sw > pw + 2.0, "automatic {sw}, explicit {pw}");
    let hit_x = (sw + pw) / 2.0;
    assert_eq!(engine.hit_test_paragraph_view(&small.as_view(), 1000.0, hit_x, 5.0), Some(NodeId::ROOT));
    assert_eq!(engine.hit_test_paragraph_view(&pinned.as_view(), 1000.0, hit_x, 5.0), None);
    assert_eq!(span(&engine, &pinned), span(&engine, &large) / 4.0);

    let width = (sw + pw) * 0.5;
    let mut wrapped = small;
    wrapped.span.word_break = nativeview_tables::tables::WordBreak::BreakAll as u8;
    let mut unwrapped = pinned;
    unwrapped.span.word_break = wrapped.span.word_break;
    let height = |p: &SceneParagraph| engine.measure_paragraph_view(&p.as_view(), Some(width)).1;
    assert!(height(&wrapped) > height(&unwrapped));
    assert_eq!(engine.paragraph_text_layout(&unwrapped, width).lines.len(), 1);
    assert_eq!(engine.paragraph_text_layout(&wrapped, width).lines.len(), 2);
}

#[test]
fn placeholder_run_default_weight_agrees_with_the_shaped_face() {
    use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
    let Some((engine, family)) = sf_engine() else { return };
    let mut label = run("AV", &family, 16.0, &[]);
    label.font_weight = 0;
    let mut widget = run("\u{fffc}", &family, 12.0, &[]);
    widget.text_off = ArenaOffset(2);
    widget.run_flags = TextRunFlags::PLACEHOLDER;
    let mut p = para("AV\u{fffc}", &family, vec![label, widget], &[]);
    p.span.flags |= NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS;
    let mut out = ShapedParagraph::default();
    assert!(engine.shape_paragraph(&p, 500.0, &mut out));
    assert_eq!(out.glyphs.len(), 2);
    assert!(out.glyphs.iter().all(|g| g.font_weight == 400));
}

#[cfg(target_os = "macos")]
#[test]
fn color_boundaries_preserve_kerning_ligatures_and_arabic_joining() {
    for (file, first, last) in [
        ("SFNS.ttf", "A", "V"),
        ("SFNS.ttf", "f", "i"),
        ("SFArabic.ttf", "مر", "حبا"),
    ] {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_file(format!("/System/Library/Fonts/{file}")).unwrap();
        let family = db.faces().next().unwrap().families[0].0.clone();
        let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
        let text = format!("{first}{last}");
        let mut right = run(last, &family, 20.0, &[]);
        right.text_off = ArenaOffset(first.len() as u32);
        right.color = 0xFFFF_00FF;
        let shape = |runs| {
            let p = para(&text, &family, runs, &[]);
            let mut out = ShapedParagraph::default();
            assert!(engine.shape_paragraph(&p, 500.0, &mut out));
            out.glyphs
        };
        let full = shape(vec![run(&text, &family, 20.0, &[])]);
        let split = shape(vec![run(first, &family, 20.0, &[]), right]);
        assert!(!full.is_empty());
        assert_eq!(full.len(), split.len(), "{text}");
        for (a, b) in full.iter().zip(&split) {
            assert_eq!((a.glyph_id, a.x, a.y), (b.glyph_id, b.x, b.y), "{text}");
        }
        if split.len() > 1 {
            assert!(split.iter().any(|g| g.run_idx == 1 && g.color.to_u32() == right.color));
        }
    }
}

#[test]
fn balanced_height_probe_emits_only_paragraphs_laid_out_at_the_current_width() {
    use nativeview_tables::tables::TextWrap;
    let Some((engine, family)) = sf_engine() else { return };
    let text = "one\ntwo\nthree\nfour";
    let mut r = run(text, &family, 32.0, &[]);
    r.line_height_unit = nativeview_abi::NV_LINE_HEIGHT_POINTS;
    r.line_height = 4.0;
    let mut p = para(text, &family, vec![r], &[]);
    p.span.max_lines = 1;
    p.span.text_wrap = TextWrap::Balance as u8;
    let mut fs = engine.lock_font_system();
    let buffer = super::build_paragraph_buffer(&mut fs, &p.as_view(), Some(300.0)).unwrap();
    let lines = buffer.layout_runs().map(|r| r.line_i).collect::<Vec<_>>();
    assert_eq!(lines, [0, 1]);
}
