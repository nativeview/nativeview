//! Aligned glyph clusters and highlight geometry shared by desktop text renderers.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    CaretRect, SelectionHandleGeometry, TextCluster, TextHighlightKind, TextHighlightSpan,
    TextLayout, TextLine, clamp_char_boundary, paragraph_start_byte, resolve_highlight_color,
    selection_handle_color,
};

pub(super) fn push_aligned_layout_run(
    text: &str,
    run: &cosmic_text::LayoutRun<'_>,
    adj_slice: Option<&[(f32, f32)]>,
    align_x: f32,
    cur_para_line: &mut Option<usize>,
    para_base: &mut usize,
    out: &mut TextLayout,
) {
    let first = out.clusters.len();
    let wraps_on = *cur_para_line == Some(run.line_i);
    if !wraps_on {
        *cur_para_line = Some(run.line_i);
        *para_base = paragraph_start_byte(text, run.line_i);
    }
    let base = *para_base;
    for (g_idx, g) in run.glyphs.iter().enumerate() {
        let start = clamp_char_boundary(text, base + g.start);
        let end = clamp_char_boundary(text, base + g.end).max(start);
        let (raw_x, raw_w) = adj_slice
            .and_then(|s| s.get(g_idx).copied())
            .unwrap_or((g.x, g.w));
        let (x, width) = (align_x + raw_x, raw_w.max(0.0));
        match out.clusters[first..].last_mut() {
            Some(c) if c.start == start && c.end == end => {
                if c.width == 0.0 {
                    (c.x, c.width) = (x, width);
                } else if width > 0.0 {
                    let right = (c.x + c.width).max(x + width);
                    c.x = c.x.min(x);
                    c.width = right - c.x;
                }
            }
            _ => out.clusters.push(TextCluster {
                start,
                end,
                x,
                width,
                rtl: g.level.is_rtl(),
            }),
        }
    }
    out.clusters[first..].sort_by_key(|c| c.start);
    let start = if wraps_on {
        out.clusters.get(first).map_or(base, |c| c.start)
    } else {
        base
    };
    if wraps_on && let Some(line) = out.lines.last_mut() {
        line.end = start;
    }
    let end = text[start..]
        .find(['\n', '\r'])
        .map_or(text.len(), |at| start + at);
    out.lines.push(TextLine {
        start,
        end,
        y: run.line_top,
        height: run.line_height.max(1.0),
        rtl: run.rtl,
        clusters: first..out.clusters.len(),
    });
}

pub(super) fn emit_paragraph_highlights(
    text: &str,
    layout: &TextLayout,
    highlights: &[TextHighlightSpan],
    para_dark: bool,
    rects_out: &mut Vec<(LayoutRect, ColorRgba)>,
    handles_out: &mut Vec<(SelectionHandleGeometry, ColorRgba)>,
) {
    let mut scratch: Vec<CaretRect> = Vec::new();
    for pass in [
        TextHighlightKind::FindPassive,
        TextHighlightKind::FindActive,
        TextHighlightKind::Selection,
    ] {
        for &hl in highlights {
            if hl.kind != pass || hl.start_byte >= hl.end_byte {
                continue;
            }
            let dark = para_dark;
            let s = clamp_char_boundary(text, hl.start_byte as usize);
            let e = clamp_char_boundary(text, hl.end_byte as usize);
            if s >= e {
                continue;
            }
            let (sh, eh) = layout.selection_geometry_into(
                text,
                s..e,
                hl.show_start_handle(),
                hl.show_end_handle(),
                &mut scratch,
            );
            let fill = resolve_highlight_color(hl.kind, hl.color, dark);
            if fill.a > 0 {
                for r in &scratch {
                    if r.width > 0.0 && r.height > 0.0 {
                        rects_out.push((
                            LayoutRect { x: r.x, y: r.y, width: r.width, height: r.height },
                            fill,
                        ));
                    }
                }
            }
            let hcol = selection_handle_color(dark);
            if let Some(h) = sh {
                handles_out.push((h, hcol));
            }
            if let Some(h) = eh {
                handles_out.push((h, hcol));
            }
        }
    }
}

#[cfg(test)]
mod text_wrap_and_placeholder_tests {
    use crate::paragraph::ShapedParagraph;
    use crate::CosmicTextEngine;
    use nativeview_abi::{
        ArenaOffset, ByteLen, NodeId, NvFontSetting, NvParagraphSpan, NvStrSlice,
        NvTextParagraphView, NvTextRun, ParagraphRunCount, ParagraphRunIndex, TextRunFlags,
        NV_BASE_DIR_AUTO, NV_LINE_HEIGHT_AUTO, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
        NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
    };
    use nativeview_compositor::SceneParagraph;
    use nativeview_tables::font_settings::FontTag;
    use nativeview_tables::tables::TextWrap;

    fn deterministic_engine() -> Option<CosmicTextEngine> {
        for path in [
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                let mut db = cosmic_text::fontdb::Database::new();
                db.load_font_data(bytes);
                return Some(CosmicTextEngine::with_locale_and_db("en-US", db));
            }
        }
        let eng = CosmicTextEngine::new();
        eng.has_system_fonts().then_some(eng)
    }

    #[test]
    fn cosmic_text_wrap_balance_and_pretty_strictly_improve_breaks() {
        let Some(engine) = deterministic_engine() else { return };
        let make_para = |txt: &str, wrap: TextWrap| SceneParagraph {
            runs: vec![NvTextRun {
                text_off: ArenaOffset::ZERO, text_len: ByteLen(txt.len() as u32), node_id: NodeId::ROOT,
                color: 0xFFFF_FFFF, font_size: 16.0, font_weight: 400,
                line_height_unit: NV_LINE_HEIGHT_AUTO, run_flags: TextRunFlags::EMPTY, ..NvTextRun::default()
            }],
            text: txt.to_owned(), families: String::new(),
            span: NvParagraphSpan {
                owner_node_id: NodeId::ROOT, text_off: ArenaOffset::ZERO, text_len: ByteLen(txt.len() as u32),
                full_text_off: ArenaOffset::ZERO, full_text_len: ByteLen(txt.len() as u32),
                run_off: ParagraphRunIndex::ZERO, run_len: ParagraphRunCount(1),
                base_direction: NV_BASE_DIR_AUTO, flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
                text_wrap: wrap.to_word() as u8, _reserved: 0, ..NvParagraphSpan::default()
            },
            ..SceneParagraph::default()
        };
        let line_w = |tl: &nativeview_layout::TextLayout, idx: usize| {
            let r = tl.lines[idx].clusters.clone();
            tl.clusters[r].iter().map(|c| c.width).sum::<f32>()
        };
        let measure_single = |txt: &str| {
            let p = make_para(txt, TextWrap::Wrap);
            engine.measure_paragraph_view(&p.as_view(), None).0
        };

        // Derive bounded width directly from measured prefix + orphan word so the test is
        // 100% deterministic across every font metric on macOS/Linux/Windows.
        let heading_prefix = "Designing balanced headings";
        let heading = "Designing balanced headings now";
        let heading_w = (measure_single(heading_prefix) + 8.0).ceil();
        let greedy = engine.paragraph_text_layout(&make_para(heading, TextWrap::Wrap), heading_w);
        let balanced = engine.paragraph_text_layout(&make_para(heading, TextWrap::Balance), heading_w);
        assert_eq!(greedy.lines.len(), 2, "expected 2-line heading wrap at width {heading_w}");
        assert_eq!(balanced.lines.len(), greedy.lines.len(), "balance preserves line count");
        let g_spread = (line_w(&greedy, 0) - line_w(&greedy, 1)).abs();
        let b_spread = (line_w(&balanced, 0) - line_w(&balanced, 1)).abs();
        assert!(b_spread < g_spread, "balance spread {b_spread} must be strictly < greedy {g_spread}");

        // Derive width so the first 8 words fit on line 0 and "ok" is a short orphan (< 35% of prev line).
        let orphan_prefix = "A concise opening sentence whose final word is";
        let orphan = "A concise opening sentence whose final word is ok";
        let orphan_w = (measure_single(orphan_prefix) + 8.0).ceil();
        let g_or = engine.paragraph_text_layout(&make_para(orphan, TextWrap::Wrap), orphan_w);
        let p_or = engine.paragraph_text_layout(&make_para(orphan, TextWrap::Pretty), orphan_w);
        assert_eq!(g_or.lines.len(), 2, "expected 2-line orphan wrap at width {orphan_w}");
        assert_eq!(p_or.lines.len(), g_or.lines.len(), "pretty preserves line count");
        let g_prev = line_w(&g_or, 0);
        let g_last = line_w(&g_or, 1);
        assert!(
            g_last < g_prev * 0.35,
            "initial greedy layout must have an orphan last line: prev={g_prev}, last={g_last}"
        );
        let p_last = line_w(&p_or, 1);
        assert!(p_last > g_last, "pretty final line {p_last} must strictly exceed greedy orphan {g_last}");
    }

    #[test]
    fn placeholder_text_layout_clusters_and_hard_breaks() {
        let Some(engine) = deterministic_engine() else { return };
        let txt = "Press \u{FFFC} now\n\nEnd\n";
        let para = SceneParagraph {
            runs: vec![
                NvTextRun {
                    text_off: ArenaOffset(0), text_len: ByteLen(6), node_id: NodeId::ROOT,
                    color: 0xFFFF_FFFF, font_size: 16.0, font_weight: 400,
                    line_height_unit: NV_LINE_HEIGHT_AUTO, run_flags: TextRunFlags::EMPTY, ..NvTextRun::default()
                },
                NvTextRun {
                    text_off: ArenaOffset(6), text_len: ByteLen(3), node_id: NodeId::ROOT,
                    font_size: 28.0, line_height: 22.0, run_flags: TextRunFlags::PLACEHOLDER, ..NvTextRun::default()
                },
                NvTextRun {
                    text_off: ArenaOffset(9), text_len: ByteLen((txt.len() - 9) as u32), node_id: NodeId::ROOT,
                    color: 0xFFFF_FFFF, font_size: 16.0, font_weight: 400,
                    line_height_unit: NV_LINE_HEIGHT_AUTO, run_flags: TextRunFlags::EMPTY, ..NvTextRun::default()
                },
            ],
            text: txt.to_owned(),
            families: String::new(),
            span: NvParagraphSpan {
                owner_node_id: NodeId::ROOT, text_off: ArenaOffset::ZERO, text_len: ByteLen(txt.len() as u32),
                full_text_off: ArenaOffset::ZERO, full_text_len: ByteLen(txt.len() as u32),
                run_off: ParagraphRunIndex::ZERO, run_len: ParagraphRunCount(3),
                base_direction: NV_BASE_DIR_AUTO, flags: NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
                ..NvParagraphSpan::default()
            },
            ..SceneParagraph::default()
        };
        let tl = engine.paragraph_text_layout(&para, 300.0);
        // "Press <obj> now", empty line between \n\n, "End", and trailing empty line after final \n.
        assert_eq!(tl.lines.len(), 4, "expected 4 lines including empty & trailing hard-break lines");
        assert!(tl.clusters.len() >= 11, "expected per-glyph clusters, got {}", tl.clusters.len());
        assert_eq!(tl.lines[1].start, tl.lines[1].end, "middle empty line has empty byte range");
        assert!(tl.lines[1].start > tl.lines[0].end, "middle empty line must advance past first \\n");
        assert_eq!(tl.lines[3].start, txt.len(), "trailing newline emits final empty line at text end");
    }

    #[test]
    fn variable_font_measure_and_shape_widen_without_glyph_overlap() {
        let path = "/System/Library/Fonts/Supplemental/Skia.ttf";
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(bytes);
        let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
        let text = "NativeView";
        let family = "Skia";
        let make_run = |fv_id: u32, var_len: u16| NvTextRun {
            text_off: ArenaOffset::ZERO,
            text_len: ByteLen(text.len() as u32),
            node_id: NodeId::ROOT,
            color: 0xFFFF_FFFF,
            background: 0,
            font_size: 32.0,
            letter_spacing: 0.0,
            line_height: 0.0,
            font_family_off: ArenaOffset::ZERO,
            font_family_len: ByteLen(family.len() as u32),
            font_weight: 400,
            line_height_unit: NV_LINE_HEIGHT_AUTO,
            font_style: 0,
            run_flags: TextRunFlags::EMPTY,
            font_variations: fv_id,
            font_var_len: var_len,
            ..NvTextRun::default()
        };
        let narrow_axes = [
            NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 1.0 },
            NvFontSetting { tag: FontTag::WDTH.to_be_u32(), value: 0.7 },
        ];
        let wide_axes = [
            NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 2.5 },
            NvFontSetting { tag: FontTag::WDTH.to_be_u32(), value: 1.25 },
        ];
        let run_n = make_run(1, 2);
        let run_w = make_run(2, 2);
        let view_for = |r: &NvTextRun, axes: &[NvFontSetting]| NvTextParagraphView {
            max_lines: 0,
            run_count: 1,
            text_align: 0,
            white_space: 0,
            word_break: 0,
            overflow_wrap: 0,
            base_direction: NV_BASE_DIR_AUTO,
            flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            text_wrap: 0,
            _reserved: 0,
            text: NvStrSlice::from_str(text),
            font_families_slab: NvStrSlice::from_str(family),
            runs: r,
            font_settings: axes.as_ptr(),
            font_setting_count: axes.len() as u32,
            _pad: 0,
        };
        let v_narrow = view_for(&run_n, &narrow_axes);
        let v_wide = view_for(&run_w, &wide_axes);
        assert_eq!(
            nativeview_layout::single_run_text_style(&v_wide, &run_w)
                .font_variations
                .raw(),
            2
        );

        let (w_narrow, _) = engine.measure_paragraph_view(&v_narrow, None);
        let (w_wide, _) = engine.measure_paragraph_view(&v_wide, None);
        assert!(
            w_wide > w_narrow + 5.0,
            "measure_paragraph_view must reflect wdth/wght axes: narrow={w_narrow}, wide={w_wide}"
        );

        let make_para = |r: NvTextRun, axes: &[NvFontSetting]| SceneParagraph {
            runs: vec![r],
            text: text.to_owned(),
            families: family.to_owned(),
            span: NvParagraphSpan {
                owner_node_id: NodeId::ROOT,
                text_off: ArenaOffset::ZERO,
                text_len: ByteLen(text.len() as u32),
                full_text_off: ArenaOffset::ZERO,
                full_text_len: ByteLen(text.len() as u32),
                run_off: ParagraphRunIndex::ZERO,
                run_len: ParagraphRunCount(1),
                max_lines: 0,
                text_align: 0,
                white_space: 0,
                word_break: 0,
                overflow_wrap: 0,
                base_direction: NV_BASE_DIR_AUTO,
                flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
                text_wrap: 0,
                _reserved: 0,
            },
            font_settings: axes.to_vec(),
            ..SceneParagraph::default()
        };
        let mut shaped_n = ShapedParagraph::default();
        let mut shaped_w = ShapedParagraph::default();
        assert!(engine.shape_paragraph(&make_para(run_n, &narrow_axes), 1000.0, &mut shaped_n));
        assert!(engine.shape_paragraph(&make_para(run_w, &wide_axes), 1000.0, &mut shaped_w));
        assert!(shaped_w.glyphs.len() >= 5);
        let span_n = shaped_n.glyphs.last().expect("narrow last").x
            - shaped_n.glyphs.first().expect("narrow first").x;
        let span_w = shaped_w.glyphs.last().expect("wide last").x
            - shaped_w.glyphs.first().expect("wide first").x;
        assert!(
            span_w > span_n + 5.0,
            "shape_paragraph must widen glyph positions: narrow={span_n}, wide={span_w}"
        );
        for pair in shaped_w.glyphs.windows(2) {
            assert!(
                pair[1].x >= pair[0].x,
                "glyphs must not overlap backwards: {pair:?}"
            );
        }
        // Regression guard: when `axes` sets an integer `wght` in Skia.ttf's non-CSS range
        // (`0.48..=3.2`), `compute_varied_advance_deltas` must match cosmic-text's `Weight(1)`
        // base location (near-zero delta) rather than clamping `base_weight` to `100..=900`.
        let face_id = shaped_n.glyphs[0].font_id;
        let gids: Vec<u16> = shaped_n.glyphs.iter().map(|g| g.glyph_id.raw()).collect();
        let mut deltas = Vec::new();
        let wght_one = [NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 1.0 }];
        assert!(engine.compute_varied_advance_deltas(face_id, 32.0, 1, &wght_one, &gids, &mut deltas));
        assert!(
            deltas.iter().all(|d| d.abs() < 1e-3),
            "integer wght=1.0 delta must be ~0 (base_loc matches cosmic-text Weight(1)), got {deltas:?}"
        );
    }

    #[test]
    fn inline_flow_cache_is_engine_isolated_trimmed_and_breaks_glued_single_clusters() {
        let Some(e1) = deterministic_engine() else { return };
        let Some(e2) = deterministic_engine() else { return };
        let txt = "A\u{FFFC}BCDEFGH";
        let mk_run = |off: u32, len: u32, ph: bool| NvTextRun {
            text_off: ArenaOffset(off), text_len: ByteLen(len), node_id: NodeId::ROOT,
            color: 0xFFFF_FFFF, font_size: if ph { 14.0 } else { 16.0 },
            line_height: if ph { 16.0 } else { 0.0 }, font_weight: 400,
            line_height_unit: if ph { 0 } else { NV_LINE_HEIGHT_AUTO },
            run_flags: if ph { TextRunFlags::PLACEHOLDER } else { TextRunFlags::EMPTY },
            ..NvTextRun::default()
        };
        // Each glued continuation run after the placeholder is a single character (`clusters.len() == 1`).
        let runs = vec![
            mk_run(0, 1, false), mk_run(1, 3, true),
            mk_run(4, 1, false), mk_run(5, 1, false), mk_run(6, 1, false),
            mk_run(7, 1, false), mk_run(8, 1, false), mk_run(9, 1, false), mk_run(10, 1, false),
        ];
        let para = SceneParagraph {
            runs, text: txt.to_owned(), families: String::new(),
            span: NvParagraphSpan {
                owner_node_id: NodeId::ROOT, text_off: ArenaOffset::ZERO, text_len: ByteLen(txt.len() as u32),
                full_text_off: ArenaOffset::ZERO, full_text_len: ByteLen(txt.len() as u32),
                run_off: ParagraphRunIndex::ZERO, run_len: ParagraphRunCount(9),
                overflow_wrap: nativeview_tables::tables::OverflowWrap::BreakWord.to_word() as u8,
                base_direction: NV_BASE_DIR_AUTO, flags: NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
                ..NvParagraphSpan::default()
            },
            ..SceneParagraph::default()
        };
        let tl = e1.paragraph_text_layout(&para, 42.0);
        // Assert the glued continuation group "BCDEFGH" (bytes 4..11) ITSELF spans >= 2 lines
        // and every line's cluster visual extent stays within the 42px wrap bound.
        let mut glued_lines = 0usize;
        for line in &tl.lines {
            let cs = &tl.clusters[line.clusters.clone()];
            if cs.iter().any(|c| c.start >= 4 && c.end <= 11) {
                glued_lines += 1;
            }
            if !cs.is_empty() {
                let min_x = cs.iter().fold(f32::INFINITY, |m, c| m.min(c.x));
                let max_x = cs.iter().fold(f32::NEG_INFINITY, |m, c| m.max(c.x + c.width));
                let extent = (max_x - min_x).max(0.0);
                assert!(extent <= 43.0, "line extent {extent} exceeded 42px emergency wrap bound");
            }
        }
        assert!(glued_lines >= 2, "glued group 'BCDEFGH' must span >= 2 lines, got {glued_lines}");
        assert!(!e1.inline_flow_cache.lock().expect("lock").is_empty());
        assert_eq!(e2.inline_flow_cache.lock().expect("lock").len(), 0, "cache must be isolated per engine");
        let outcome = e1.trim_memory(nativeview_resources::MemoryPressureLevel::Critical);
        assert!(outcome.entries_evicted >= 1 && outcome.bytes_freed > 0);
        assert_eq!(e1.inline_flow_cache.lock().expect("lock").len(), 0);
        assert!(e1.inline_flow_scratch.lock().expect("lock").is_none(), "critical trim releases scratch");
    }
}
