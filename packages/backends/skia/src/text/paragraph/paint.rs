//! Skia `TextBlob` shaping for multi-run [`SceneParagraph`]s.

use nativeview_abi::{ColorRgba, TextRunFlags};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::TextDecoration;

use super::{
    build_paragraph_buffer, effective_paragraph_align, vertical_align_shift, SkiaParagraphGlyph,
    SkiaShapedParagraph,
};
use crate::retained::paragraph_arena::SceneParagraph;
use crate::text::CosmicTextEngine;
use crate::text_cache::{
    line_align_offset_logical, sanitize_font_size, sanitize_font_weight, wrap_width_from_rect,
};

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
    decor_rects: &mut Vec<(LayoutRect, ColorRgba)>,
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
            let gx1 = gx0 + glyphs[j].w.max(0.0);
            x0 = x0.min(gx0);
            x1 = x1.max(gx1);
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
            let vshift = vertical_align_shift(run.vertical_align, fs);
            if !hidden && fg.a > 0 {
                let thickness = (fs * 0.075).max(1.0);
                let deco = TextDecoration::from_bits_truncate(run.text_decoration);
                if deco.contains(TextDecoration::UNDERLINE) {
                    decor_rects.push((
                        LayoutRect {
                            x: x0,
                            y: line_y + vshift + (fs * 0.14).max(1.5),
                            width: seg_w,
                            height: thickness,
                        },
                        fg,
                    ));
                }
                if deco.contains(TextDecoration::LINE_THROUGH) {
                    decor_rects.push((
                        LayoutRect {
                            x: x0,
                            y: line_y + vshift - fs * 0.30,
                            width: seg_w,
                            height: thickness,
                        },
                        fg,
                    ));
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
    /// Shapes a multi-run [`SceneParagraph`] into per-color logical glyphs and decoration/highlight
    /// rectangles for Skia `TextBlob` assembly.
    pub fn shape_paragraph_for_skia(
        &self,
        para: &SceneParagraph,
        box_width: f32,
        out: &mut SkiaShapedParagraph,
    ) -> bool {
        out.clear();
        if para.text.is_empty() || para.runs.is_empty() || !self.has_system_fonts() {
            return self.has_system_fonts();
        }
        let view = para.as_view();
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        let mut font_system = self.lock_font_system();
        let Some(buffer) = build_paragraph_buffer(&mut font_system, &view, wrap_w) else {
            return true;
        };

        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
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
                let vshift =
                    vertical_align_shift(run.vertical_align, sanitize_font_size(run.font_size));
                let gx = align_x + glyph.x + glyph.font_size * glyph.x_offset;
                let gy = layout_run.line_y + vshift + glyph.y - glyph.font_size * glyph.y_offset;
                if gx.is_finite() && gy.is_finite() && glyph.font_size.is_finite() {
                    out.glyphs.push(SkiaParagraphGlyph {
                        font_id: glyph.font_id,
                        glyph_id: glyph.glyph_id,
                        font_size: glyph.font_size,
                        font_weight: sanitize_font_weight(run.font_weight),
                        color,
                        x: gx,
                        y: gy,
                    });
                }
            }
        }
        true
    }
}
