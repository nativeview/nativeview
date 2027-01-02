//! Backend-neutral multi-run [`SceneParagraph`] shaping, decoration and alignment.

use cosmic_text::{Attrs, Stretch, Style, Weight};
use nativeview_abi::{ColorRgba, NvFontSetting, NvTextRun, TextRunFlags};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    HeuristicTextMeasurer, TextLayout, TextMeasurer, single_run_text_style,
};
use nativeview_tables::tables::{TextDecoration, TextDecorationStyle};

use super::highlights::{emit_paragraph_highlights, push_aligned_layout_run};

use super::{
    build_paragraph_buffer, effective_paragraph_align, ParagraphGlyph, ShapedParagraph,
    TextDecorStroke,
};
use crate::cache::{
    line_align_offset_logical, sanitize_font_size, sanitize_font_weight,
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

/// Appends the decoration lines of `run` between `x` and `x + width` on the line at `line_y`.
///
/// A thickness of its own keeps the edge towards the text where it was (an underline grows down, an
/// overline up) and the middle of a strike-through.
pub(super) fn push_decor_strokes(
    run: &NvTextRun,
    x: f32,
    width: f32,
    line_y: f32,
    out: &mut Vec<TextDecorStroke>,
) {
    let deco = TextDecoration::from_bits_truncate(run.text_decoration);
    let color = ColorRgba::from_u32(run.decoration_color());
    if deco.is_empty() || color.a == 0 || run.run_flags.contains(TextRunFlags::HIDDEN) || width <= 0.0 {
        return;
    }
    let fs = sanitize_font_size(run.font_size);
    let baseline = line_y - run.baseline_shift;
    let own = (fs * 0.075).max(1.0);
    let thickness = run.decoration_thickness().unwrap_or(own);
    let has_thickness = run.decoration_thickness().is_some();
    let style = TextDecorationStyle::from_word(u32::from(run.text_decoration_style));
    // `towards` is the side a second line lies on: below an underline, above an overline, on both
    // sides of the middle of a strike-through.
    let mut push = |top: f32, towards: f32, measured: bool| {
        let mut stroke = |y: f32, height: f32, style| {
            let rect = LayoutRect { x, y, width, height };
            out.push(TextDecorStroke { rect, baseline, color, style, over_text: towards == 0.0 });
        };
        if style != TextDecorationStyle::Double {
            stroke(top, thickness, style);
        } else if measured {
            let apart = thickness + 1.0;
            let first = top - (1.0 - towards.abs()) * apart * 0.5;
            let second = first + if towards < 0.0 { -apart } else { apart };
            stroke(first, thickness, TextDecorationStyle::Solid);
            stroke(second, thickness, TextDecorationStyle::Solid);
        } else {
            let gap = (own * 2.2).max(2.2);
            let bar = (own * 0.75).max(1.0);
            stroke(top - gap * 0.5, bar, TextDecorationStyle::Solid);
            stroke(top + gap * 0.5, bar, TextDecorationStyle::Solid);
        }
    };
    if deco.contains(TextDecoration::UNDERLINE) {
        let offset = run.underline_offset();
        push(baseline + offset.unwrap_or((fs * 0.14).max(1.5)), 1.0, has_thickness || offset.is_some());
    }
    if deco.contains(TextDecoration::OVERLINE) {
        push(baseline - fs * 0.85 + own - thickness, -1.0, has_thickness);
    }
    if deco.contains(TextDecoration::LINE_THROUGH) {
        push(baseline - fs * 0.30 + (own - thickness) * 0.5, 0.0, has_thickness);
    }
}

/// Appends background, underline, strikethrough, and focus rects for one laid-out visual line.
#[allow(clippy::too_many_arguments)]
fn collect_line_span_rects(
    glyphs: &[cosmic_text::LayoutGlyph],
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
        let mut x0 = align_x + glyphs[i].x;
        let mut x1 = x0 + glyphs[i].w.max(0.0);
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].metadata == run_idx {
            let gx0 = align_x + glyphs[j].x;
            x0 = x0.min(gx0);
            x1 = x1.max(gx0 + glyphs[j].w.max(0.0));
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
            push_decor_strokes(run, x0, seg_w, line_y, decor_rects);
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
        if (para.span.flags & nativeview_abi::NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0 {
            let ok = self.shape_placeholder_paragraph(para, box_width, out);
            if ok && !para.highlights.is_empty() {
                let text_layout = self.placeholder_text_layout(para, box_width);
                emit_paragraph_highlights(
                    &para.text,
                    &text_layout,
                    &para.highlights,
                    para.dark_scheme,
                    &mut out.highlight_rects,
                    &mut out.handles,
                );
            }
            return ok;
        }
        let view = para.as_view();
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        let buffer = {
            let mut font_system = self.lock_font_system();
            let buf = build_paragraph_buffer(&mut font_system, &view, wrap_w);
            self.sync_loaded_font_count(&font_system);
            buf
        };
        let Some(buffer) = buffer else {
            return true;
        };

        let want_layout = !para.highlights.is_empty();
        let mut text_layout = TextLayout::default();
        let mut cur_para_line: Option<usize> = None;
        let mut para_base = 0usize;
        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
            if want_layout {
                push_aligned_layout_run(
                    &para.text,
                    &layout_run,
                    align_x,
                    &mut cur_para_line,
                    &mut para_base,
                    &mut text_layout,
                );
            }
            collect_line_span_rects(
                layout_run.glyphs,
                para,
                align_x,
                layout_run.line_top,
                layout_run.line_y,
                layout_run.line_height,
                &mut out.bg_rects,
                &mut out.decor_rects,
                &mut out.focus_rects,
            );
            for glyph in layout_run.glyphs {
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
                let gx = align_x + glyph.x + glyph.font_size * glyph.x_offset;
                let gy = layout_run.line_y + vshift + glyph.y - glyph.font_size * glyph.y_offset;
                if gx.is_finite() && gy.is_finite() && glyph.font_size.is_finite() {
                    out.glyphs.push(ParagraphGlyph {
                        font_id: glyph.font_id,
                        glyph_id: crate::GlyphId(glyph.glyph_id),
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
        if want_layout {
            emit_paragraph_highlights(
                &para.text,
                &text_layout,
                &para.highlights,
                para.dark_scheme,
                &mut out.highlight_rects,
                &mut out.handles,
            );
        }
        true
    }

    /// Computes a full aligned [`TextLayout`] for `para` at `box_width` (reused by pointer
    /// hit-testing, caret positioning, and selection-range geometry on Skia desktop hosts).
    pub fn paragraph_text_layout(&self, para: &SceneParagraph, box_width: f32) -> TextLayout {
        if para.text.is_empty() || para.runs.is_empty() {
            return TextLayout::empty(16.0);
        }
        if (para.span.flags & nativeview_abi::NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0
            && self.has_system_fonts()
        {
            return self.placeholder_text_layout(para, box_width);
        }
        if !self.has_system_fonts() {
            let view = para.as_view();
            let style = single_run_text_style(&view, &para.runs[0]);
            return HeuristicTextMeasurer.text_layout(
                &para.text,
                &style,
                &[],
                wrap_width_from_rect(box_width),
            );
        }
        let view = para.as_view();
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        let buffer = {
            let mut font_system = self.lock_font_system();
            let buf = build_paragraph_buffer(&mut font_system, &view, wrap_w);
            self.sync_loaded_font_count(&font_system);
            buf
        };
        let Some(buffer) = buffer else {
            return TextLayout::empty(16.0);
        };
        let mut text_layout = TextLayout::default();
        let mut cur_para_line: Option<usize> = None;
        let mut para_base = 0usize;
        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
            push_aligned_layout_run(
                &para.text,
                &layout_run,
                align_x,
                &mut cur_para_line,
                &mut para_base,
                &mut text_layout,
            );
        }
        if text_layout.lines.is_empty() {
            TextLayout::empty(16.0)
        } else {
            text_layout
        }
    }
}
