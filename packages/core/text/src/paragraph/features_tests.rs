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
