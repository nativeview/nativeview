//! Backend-neutral multi-run [`SceneParagraph`] shaping and OpenType variable-font advance
//! reconciliation via `skrifa`.

use cosmic_text::{Attrs, Stretch, Style, Weight};
use nativeview_abi::{ColorRgba, NvFontSetting, NvTextParagraphView, TextRunFlags};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    paragraph_run_variations, paragraph_runs, paragraph_text_str, run_line_height_points,
};
use nativeview_tables::font_settings::FontTag;
use nativeview_tables::tables::{TextDecoration, TextDecorationStyle};

use super::{
    build_paragraph_buffer, effective_paragraph_align, ParagraphGlyph, ShapedParagraph,
    TextDecorStroke,
};
use crate::cache::{
    line_align_offset_logical, line_height_for, sanitize_font_size, sanitize_font_weight,
    wrap_width_from_rect,
};
use crate::CosmicTextEngine;

#[inline]
pub(super) fn apply_variation_attrs<'a>(
    mut attrs: Attrs<'a>,
    axes: &[NvFontSetting],
) -> Attrs<'a> {
    const TAG_WGHT: u32 = u32::from_be_bytes(*b"wght");
    const TAG_WDTH: u32 = u32::from_be_bytes(*b"wdth");
    const TAG_ITAL: u32 = u32::from_be_bytes(*b"ital");
    const TAG_SLNT: u32 = u32::from_be_bytes(*b"slnt");
    for ax in axes {
        if !ax.value.is_finite() {
            continue;
        }
        match ax.tag {
            TAG_WGHT => attrs = attrs.weight(Weight(ax.value.round().clamp(1.0, 1000.0) as u16)),
            TAG_WDTH => {
                let s = if ax.value <= 56.25 {
                    Stretch::UltraCondensed
                } else if ax.value <= 68.75 {
                    Stretch::ExtraCondensed
                } else if ax.value <= 81.25 {
                    Stretch::Condensed
                } else if ax.value <= 93.75 {
                    Stretch::SemiCondensed
                } else if ax.value <= 106.25 {
                    Stretch::Normal
                } else if ax.value <= 118.75 {
                    Stretch::SemiExpanded
                } else if ax.value <= 137.5 {
                    Stretch::Expanded
                } else if ax.value <= 175.0 {
                    Stretch::ExtraExpanded
                } else {
                    Stretch::UltraExpanded
                };
                attrs = attrs.stretch(s);
            }
            TAG_ITAL if ax.value >= 0.5 => attrs = attrs.style(Style::Italic),
            TAG_SLNT if ax.value != 0.0 => attrs = attrs.style(Style::Oblique),
            _ => {}
        }
    }
    attrs
}

#[inline]
fn effective_base_weight(run_weight: u16, axes: &[NvFontSetting]) -> u16 {
    for ax in axes {
        if ax.tag == FontTag::WGHT.to_be_u32() && ax.value.is_finite() {
            return ax.value.round().clamp(1.0, 1000.0) as u16;
        }
    }
    sanitize_font_weight(run_weight)
}

/// Computes adjusted `(x, w)` for each glyph on one visual line by adding `skrifa`'s varied
/// horizontal advance delta (`varied_adv - base_adv`) whenever a glyph belongs to a run with
/// non-empty OpenType variation axes. Returns the adjusted total line width.
fn adjust_line_glyphs_for_variations<'a, F>(
    engine: &CosmicTextEngine,
    glyphs: &[cosmic_text::LayoutGlyph],
    run_weight_and_axes: F,
    out_xw: &mut Vec<(f32, f32)>,
) -> f32
where
    F: Fn(usize) -> (u16, &'a [NvFontSetting]),
{
    out_xw.clear();
    out_xw.reserve(glyphs.len());
    let mut glyph_ids: Vec<u16> = Vec::new();
    let mut deltas: Vec<f32> = Vec::new();
    let mut cum_delta = 0.0f32;
    let mut max_right = 0.0f32;
    let mut i = 0usize;
    while i < glyphs.len() {
        let run_idx = glyphs[i].metadata;
        let face_id = glyphs[i].font_id;
        let fs = glyphs[i].font_size;
        let fs_bits = fs.to_bits();
        let mut j = i + 1;
        while j < glyphs.len()
            && glyphs[j].metadata == run_idx
            && glyphs[j].font_id == face_id
            && glyphs[j].font_size.to_bits() == fs_bits
        {
            j += 1;
        }
        let (run_w, axes) = run_weight_and_axes(run_idx);
        let computed = if !axes.is_empty() && fs.is_finite() && fs > 0.0 {
            glyph_ids.clear();
            glyph_ids.extend(glyphs[i..j].iter().map(|g| g.glyph_id));
            engine.compute_varied_advance_deltas(
                face_id,
                fs,
                effective_base_weight(run_w, axes),
                axes,
                &glyph_ids,
                &mut deltas,
            )
        } else {
            false
        };
        for (k, g) in glyphs[i..j].iter().enumerate() {
            let d = if computed {
                deltas.get(k).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            let nx = g.x + cum_delta;
            let nw = (g.w + d).max(0.0);
            cum_delta += d;
            max_right = max_right.max(nx + nw);
            out_xw.push((nx, nw));
        }
        i = j;
    }
    max_right
}

/// Appends background, underline, strikethrough, and focus rects for one laid-out visual line.
#[allow(clippy::too_many_arguments)]
fn collect_line_span_rects(
    glyphs: &[cosmic_text::LayoutGlyph],
    adj_xw: Option<&[(f32, f32)]>,
    para: &SceneParagraph,
    align_x: f32,
    line_top: f32,
    line_y: f32,
    line_height: f32,
    bg_rects: &mut Vec<(LayoutRect, ColorRgba)>,
    decor_rects: &mut Vec<TextDecorStroke>,
    focus_rects: &mut Vec<LayoutRect>,
) {
    let mut i = 0usize;
    while i < glyphs.len() {
        let run_idx = glyphs[i].metadata;
        let Some(run) = para.runs.get(run_idx) else {
            i += 1;
            continue;
        };
        let (gx_i, gw_i) = adj_xw
            .and_then(|s| s.get(i).copied())
            .unwrap_or((glyphs[i].x, glyphs[i].w.max(0.0)));
        let mut x0 = align_x + gx_i;
        let mut x1 = x0 + gw_i;
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].metadata == run_idx {
            let (gx_j, gw_j) = adj_xw
                .and_then(|s| s.get(j).copied())
                .unwrap_or((glyphs[j].x, glyphs[j].w.max(0.0)));
            let gx0 = align_x + gx_j;
            x0 = x0.min(gx0);
            x1 = x1.max(gx0 + gw_j);
            j += 1;
        }
        let seg_w = x1 - x0;
        if seg_w > 0.0 && seg_w.is_finite() {
            let hidden = run.run_flags.contains(TextRunFlags::HIDDEN);
            let bg = ColorRgba::from_u32(run.background);
            if !hidden && bg.a > 0 {
                bg_rects.push((
                    LayoutRect {
                        x: x0,
                        y: line_top,
                        width: seg_w,
                        height: line_height,
                    },
                    bg,
                ));
            }
            let fg = ColorRgba::from_u32(run.color);
            let fs = sanitize_font_size(run.font_size);
            let vshift = -run.baseline_shift;
            if !hidden && fg.a > 0 {
                let thickness = (fs * 0.075).max(1.0);
                let deco = TextDecoration::from_bits_truncate(run.text_decoration);
                let style = TextDecorationStyle::from_word(u32::from(run.text_decoration_style));
                if deco.contains(TextDecoration::UNDERLINE) {
                    decor_rects.push(TextDecorStroke {
                        rect: LayoutRect {
                            x: x0,
                            y: line_y + vshift + (fs * 0.14).max(1.5),
                            width: seg_w,
                            height: thickness,
                        },
                        color: fg,
                        style,
                    });
                }
                if deco.contains(TextDecoration::OVERLINE) {
                    decor_rects.push(TextDecorStroke {
                        rect: LayoutRect {
                            x: x0,
                            y: line_y + vshift - fs * 0.85,
                            width: seg_w,
                            height: thickness,
                        },
                        color: fg,
                        style,
                    });
                }
                if deco.contains(TextDecoration::LINE_THROUGH) {
                    decor_rects.push(TextDecorStroke {
                        rect: LayoutRect {
                            x: x0,
                            y: line_y + vshift - fs * 0.30,
                            width: seg_w,
                            height: thickness,
                        },
                        color: fg,
                        style,
                    });
                }
            }
            if para.is_run_focused(run_idx) {
                focus_rects.push(LayoutRect {
                    x: (x0 - 1.0).max(0.0),
                    y: line_top,
                    width: seg_w + 2.0,
                    height: line_height,
                });
            }
        }
        i = j;
    }
}

impl CosmicTextEngine {
    /// Measures a paragraph buffer that carries OpenType font variations, reconciling glyph
    /// advances via `skrifa` so box widths and line wrapping match painted glyphs.
    pub(super) fn measure_varied_paragraph_buffer(
        &self,
        view: &NvTextParagraphView,
        buffer: &cosmic_text::Buffer,
        norm_mw: Option<f32>,
    ) -> (f32, f32) {
        let text = paragraph_text_str(view);
        let runs = paragraph_runs(view);
        let lookup = |idx: usize| -> (u16, &[NvFontSetting]) {
            runs.get(idx).map_or((400, &[][..]), |r| {
                (r.font_weight, paragraph_run_variations(view, r))
            })
        };
        let mut adj_xw = Vec::new();
        let mut max_line_w = 0.0f32;
        let mut max_base_w = 0.0f32;
        let mut total_h = 0.0f32;
        let mut line_count = 0usize;
        for layout_run in buffer.layout_runs() {
            if view.max_lines > 0 && line_count >= view.max_lines as usize {
                break;
            }
            if layout_run.line_w.is_finite() {
                max_base_w = max_base_w.max(layout_run.line_w);
            }
            let adj_w =
                adjust_line_glyphs_for_variations(self, layout_run.glyphs, lookup, &mut adj_xw);
            let line_w = if adj_w.is_finite() && adj_w > 0.0 {
                adj_w
            } else {
                layout_run.line_w
            };
            if line_w.is_finite() {
                max_line_w = max_line_w.max(line_w);
            }
            let bottom = layout_run.line_top + layout_run.line_height;
            if bottom.is_finite() {
                total_h = total_h.max(bottom);
            }
            line_count += 1;
        }
        // If `wdth` widened the text past a definite `max_width`, re-shape once with an adjusted
        // wrap budget so multi-line wrapping height reflects the varied glyph width.
        if let Some(mw) = norm_mw
            && max_base_w > 0.0
            && max_line_w > mw + 1.0
        {
            let ratio = (max_line_w / max_base_w).clamp(1.0, 4.0);
            let tight_mw = (mw / ratio).max(1.0);
            let rebuf = {
                let mut fs = self.lock_font_system();
                super::build_paragraph_buffer(&mut fs, view, Some(tight_mw))
            };
            if let Some(rebuf) = rebuf {
                max_line_w = 0.0;
                total_h = 0.0;
                line_count = 0;
                for layout_run in rebuf.layout_runs() {
                    if view.max_lines > 0 && line_count >= view.max_lines as usize {
                        break;
                    }
                    let adj_w = adjust_line_glyphs_for_variations(
                        self,
                        layout_run.glyphs,
                        lookup,
                        &mut adj_xw,
                    );
                    if adj_w.is_finite() {
                        max_line_w = max_line_w.max(adj_w);
                    }
                    let bottom = layout_run.line_top + layout_run.line_height;
                    if bottom.is_finite() {
                        total_h = total_h.max(bottom);
                    }
                    line_count += 1;
                }
            }
        }
        let fallback_lh = run_line_height_points(&runs[0])
            .unwrap_or_else(|| line_height_for(sanitize_font_size(runs[0].font_size)));
        if line_count == 0 {
            let explicit_lines = text.split('\n').count().max(1) as f32;
            return (1.0, (explicit_lines * fallback_lh).ceil());
        }
        let ceiled_w = (max_line_w + 1.0).ceil().max(1.0);
        let final_w = match norm_mw {
            Some(mw) => ceiled_w.min(mw),
            None => ceiled_w,
        };
        (final_w, total_h.max(fallback_lh).ceil())
    }

    /// Shapes a multi-run [`SceneParagraph`] into backend-neutral per-color logical glyphs and
    /// decoration/highlight rectangles (consumed by both Skia and SVG backends).
    pub fn shape_paragraph(
        &self,
        para: &SceneParagraph,
        box_width: f32,
        out: &mut ShapedParagraph,
    ) -> bool {
        out.clear();
        if para.text.is_empty() || para.runs.is_empty() || !self.has_system_fonts() {
            return self.has_system_fonts();
        }
        let view = para.as_view();
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        let has_variations = para.runs.iter().any(|r| r.font_var_len > 0);
        let buffer = {
            let mut font_system = self.lock_font_system();
            let buf = build_paragraph_buffer(&mut font_system, &view, wrap_w);
            self.sync_loaded_font_count(&font_system);
            buf
        };
        let Some(buffer) = buffer else {
            return true;
        };

        let mut adj_xw: Vec<(f32, f32)> = Vec::new();
        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let line_w = if has_variations {
                let w = adjust_line_glyphs_for_variations(
                    self,
                    layout_run.glyphs,
                    |idx| {
                        (
                            para.runs.get(idx).map_or(400, |r| r.font_weight),
                            para.run_variations(idx),
                        )
                    },
                    &mut adj_xw,
                );
                if w.is_finite() && w > 0.0 {
                    w
                } else {
                    layout_run.line_w
                }
            } else {
                layout_run.line_w
            };
            let adj_slice = has_variations.then_some(adj_xw.as_slice());
            let align_x = line_align_offset_logical(align, box_width, line_w);
            collect_line_span_rects(
                layout_run.glyphs,
                adj_slice,
                para,
                align_x,
                layout_run.line_top,
                layout_run.line_y,
                layout_run.line_height,
                &mut out.bg_rects,
                &mut out.decor_rects,
                &mut out.focus_rects,
            );
            for (g_idx, glyph) in layout_run.glyphs.iter().enumerate() {
                let Some(run) = para.runs.get(glyph.metadata) else {
                    continue;
                };
                if run.run_flags.contains(TextRunFlags::HIDDEN) {
                    continue;
                }
                let color = ColorRgba::from_u32(run.color);
                if color.a == 0 {
                    continue;
                }
                let vshift = -run.baseline_shift;
                let base_x = adj_slice
                    .and_then(|s| s.get(g_idx).map(|&(x, _)| x))
                    .unwrap_or(glyph.x);
                let gx = align_x + base_x + glyph.font_size * glyph.x_offset;
                let gy = layout_run.line_y + vshift + glyph.y - glyph.font_size * glyph.y_offset;
                if gx.is_finite() && gy.is_finite() && glyph.font_size.is_finite() {
                    out.glyphs.push(ParagraphGlyph {
                        font_id: glyph.font_id,
                        glyph_id: glyph.glyph_id,
                        font_size: glyph.font_size,
                        font_weight: sanitize_font_weight(run.font_weight),
                        color,
                        run_idx: glyph.metadata as u32,
                        x: gx,
                        y: gy,
                    });
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod variation_shaping_tests {
    use super::*;
    use nativeview_abi::{
        ArenaOffset, ByteLen, NodeId, NvParagraphSpan, NvStrSlice, NvTextRun, ParagraphRunCount,
        ParagraphRunIndex, NV_BASE_DIR_AUTO, NV_LINE_HEIGHT_AUTO, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
    };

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
        let gids: Vec<u16> = shaped_n.glyphs.iter().map(|g| g.glyph_id).collect();
        let mut deltas = Vec::new();
        let wght_one = [NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 1.0 }];
        assert!(engine.compute_varied_advance_deltas(face_id, 32.0, 1, &wght_one, &gids, &mut deltas));
        assert!(
            deltas.iter().all(|d| d.abs() < 1e-3),
            "integer wght=1.0 delta must be ~0 (base_loc matches cosmic-text Weight(1)), got {deltas:?}"
        );
    }
}
