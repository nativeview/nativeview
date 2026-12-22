//! Caret rectangle placement and pointer hit-testing over styled HarfBuzz text buffers.

use nativeview_engine::editing::clamp_grapheme_boundary;
use nativeview_layout::{
    clamp_char_boundary, paragraph_start_byte, CaretRect, HeuristicTextMeasurer, TextHitPosition,
    TextMeasurer, TextStyle,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::cache::{line_height_for, sanitize_font_size};
use crate::font_source::{shape_styled_buffer, styled_wrap};
use crate::CosmicTextEngine;

impl CosmicTextEngine {
    pub(crate) fn caret_rect_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        if style.font_size == 0.0 {
            return CaretRect::default();
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.caret_rect(text, style, max_width, byte_offset);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = style
            .line_height_points()
            .unwrap_or_else(|| line_height_for(fs));
        if text.is_empty() {
            return CaretRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: lh,
            };
        }
        let target = clamp_grapheme_boundary(text, byte_offset);
        let (wrap_w, wrap, _) = styled_wrap(style, max_width);
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, style.font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w, wrap);

        let (mut first_rect, mut pending_end, mut visual_line) = (None, None, 0u32);
        for run in buffer.layout_runs() {
            if style.max_lines > 0 && visual_line >= style.max_lines {
                break;
            }
            visual_line = visual_line.saturating_add(1);
            let line_base = paragraph_start_byte(text, run.line_i);
            let run_h = run.line_height.max(lh);
            let (run_start, run_end) = run_byte_span(text, line_base, &run);
            let lead = CaretRect {
                x: run_edge_x(&run, true),
                y: run.line_top,
                width: 1.0,
                height: run_h,
            };
            if first_rect.is_none() {
                first_rect = Some(lead);
            }
            if run.glyphs.is_empty() {
                if target == line_base {
                    return lead;
                }
                if target > line_base {
                    pending_end = Some(lead);
                }
                continue;
            }
            if target >= run_start && target < run_end {
                let start_span = cluster_span_for(run.glyphs, |g| {
                    let s = line_base.saturating_add(g.start);
                    let e = line_base.saturating_add(g.end);
                    target >= s && target < e
                });
                let end_span = cluster_span_for(run.glyphs, |g| {
                    line_base.saturating_add(g.end) == target
                });
                if let (
                    Some((ex0, ex1, _, _, end_rtl)),
                    Some((sx0, sx1, sgs, sge, start_rtl)),
                ) = (end_span, start_span)
                {
                    if target == line_base.saturating_add(sgs)
                        && end_rtl == run.rtl
                        && start_rtl != run.rtl
                    {
                        let trailing = if end_rtl { ex0 } else { ex1 };
                        return CaretRect {
                            x: trailing.max(0.0),
                            y: run.line_top,
                            width: 1.0,
                            height: run_h,
                        };
                    }
                    let x = caret_x_in_span(
                        text,
                        line_base.saturating_add(sgs),
                        line_base.saturating_add(sge),
                        sx0,
                        (sx1 - sx0).max(0.0),
                        start_rtl,
                        target,
                    );
                    return CaretRect {
                        x: x.max(0.0),
                        y: run.line_top,
                        width: 1.0,
                        height: run_h,
                    };
                }
                if let Some((sx0, sx1, sgs, sge, start_rtl)) = start_span {
                    let x = caret_x_in_span(
                        text,
                        line_base.saturating_add(sgs),
                        line_base.saturating_add(sge),
                        sx0,
                        (sx1 - sx0).max(0.0),
                        start_rtl,
                        target,
                    );
                    return CaretRect {
                        x: x.max(0.0),
                        y: run.line_top,
                        width: 1.0,
                        height: run_h,
                    };
                }
                if let Some((ex0, ex1, _, _, end_rtl)) = end_span {
                    let trailing = if end_rtl { ex0 } else { ex1 };
                    return CaretRect {
                        x: trailing.max(0.0),
                        y: run.line_top,
                        width: 1.0,
                        height: run_h,
                    };
                }
            }
            if target >= run_end {
                pending_end = Some(CaretRect {
                    x: run_edge_x(&run, false),
                    y: run.line_top,
                    width: 1.0,
                    height: run_h,
                });
            }
        }
        pending_end.or(first_rect).unwrap_or(CaretRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: lh,
        })
    }

    pub(crate) fn hit_test_offset_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        if text.is_empty()
            || style.font_size == 0.0
            || !local_x.is_finite()
            || !local_y.is_finite()
        {
            return TextHitPosition::default();
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.hit_test_offset(text, style, max_width, local_x, local_y);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = style
            .line_height_points()
            .unwrap_or_else(|| line_height_for(fs));
        let (wrap_w, wrap, _) = styled_wrap(style, max_width);
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, style.font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w, wrap);

        let (mut chosen, mut visual_line) = (None, 0u32);
        for run in buffer.layout_runs() {
            if style.max_lines > 0 && visual_line >= style.max_lines {
                break;
            }
            visual_line = visual_line.saturating_add(1);
            let bottom = run.line_top + run.line_height;
            chosen = Some((paragraph_start_byte(text, run.line_i), run));
            if local_y < bottom {
                break;
            }
        }
        let Some((line_base, run)) = chosen else {
            return TextHitPosition::default();
        };
        if run.glyphs.is_empty() {
            return TextHitPosition {
                byte_offset: clamp_grapheme_boundary(text, line_base),
                trailing: false,
            };
        }
        let has_pos = run.glyphs.iter().any(|g| g.w > 0.0);
        let mut candidates = run.glyphs.iter().filter(|g| !has_pos || g.w > 0.0);
        let first = candidates.next().unwrap_or(&run.glyphs[0]);
        let (mut leftmost, mut rightmost) = (first, first);
        for g in candidates {
            if g.x < leftmost.x {
                leftmost = g;
            }
            if g.x + g.w.max(0.0) > rightmost.x + rightmost.w.max(0.0) {
                rightmost = g;
            }
        }
        if local_x <= leftmost.x {
            let rtl = leftmost.level.is_rtl();
            let raw = line_base.saturating_add(if rtl { leftmost.end } else { leftmost.start });
            return TextHitPosition {
                byte_offset: clamp_grapheme_boundary(text, raw),
                trailing: rtl,
            };
        }
        if local_x >= rightmost.x + rightmost.w.max(0.0) {
            let rtl = rightmost.level.is_rtl();
            let raw = line_base.saturating_add(if rtl { rightmost.start } else { rightmost.end });
            return TextHitPosition {
                byte_offset: clamp_grapheme_boundary(text, raw),
                trailing: !rtl,
            };
        }
        let (mut best, mut best_dist) = (leftmost, f32::INFINITY);
        for g in run.glyphs {
            if has_pos && g.w <= 0.0 {
                continue;
            }
            let (x0, x1) = (g.x, g.x + g.w.max(0.0));
            if local_x >= x0 && local_x <= x1 {
                best = g;
                break;
            }
            let dist = (local_x - (x0 + (x1 - x0) * 0.5)).abs();
            if dist < best_dist {
                best_dist = dist;
                best = g;
            }
        }
        let (x0, x1, gs, ge, rtl) =
            cluster_span_for(run.glyphs, |g| g.start == best.start && g.end == best.end)
                .unwrap_or((
                    best.x,
                    best.x + best.w.max(0.0),
                    best.start,
                    best.end,
                    best.level.is_rtl(),
                ));
        hit_offset_in_span(
            text,
            line_base.saturating_add(gs),
            line_base.saturating_add(ge),
            x0,
            (x1 - x0).max(0.0),
            rtl,
            local_x,
        )
    }
}

type ClusterSpan = (f32, f32, usize, usize, bool);

#[inline]
fn cluster_span_for(
    glyphs: &[cosmic_text::LayoutGlyph],
    mut pred: impl FnMut(&cosmic_text::LayoutGlyph) -> bool,
) -> Option<ClusterSpan> {
    let (mut pos, mut any): (Option<ClusterSpan>, Option<ClusterSpan>) = (None, None);
    for g in glyphs {
        if !pred(g) {
            continue;
        }
        let (x0, x1, rtl) = (g.x, g.x + g.w.max(0.0), g.level.is_rtl());
        let acc = if g.w > 0.0 { &mut pos } else { &mut any };
        *acc = Some(match *acc {
            Some((ax0, ax1, as0, ae0, artl)) => {
                (ax0.min(x0), ax1.max(x1), as0.min(g.start), ae0.max(g.end), artl)
            }
            None => (x0, x1, g.start, g.end, rtl),
        });
    }
    pos.or(any)
}

#[inline]
fn caret_x_in_span(
    text: &str,
    raw_s: usize,
    raw_e: usize,
    x0: f32,
    w: f32,
    rtl: bool,
    target: usize,
) -> f32 {
    let gs = clamp_char_boundary(text, raw_s);
    let ge = clamp_char_boundary(text, raw_e).max(gs);
    let (mut total, mut slot) = (0usize, 0usize);
    for (off, _) in text[gs..ge].grapheme_indices(true) {
        if gs + off < target {
            slot += 1;
        }
        total += 1;
    }
    let frac = if total > 1 {
        (slot as f32) / (total as f32)
    } else {
        0.0
    };
    if rtl {
        x0 + w * (1.0 - frac)
    } else {
        x0 + w * frac
    }
}

#[inline]
fn hit_offset_in_span(
    text: &str,
    raw_s: usize,
    raw_e: usize,
    x0: f32,
    w: f32,
    rtl: bool,
    local_x: f32,
) -> TextHitPosition {
    let gs = clamp_char_boundary(text, raw_s);
    let ge = clamp_char_boundary(text, raw_e).max(gs);
    let count = text[gs..ge].graphemes(true).count();
    if count > 1 && w > 0.0 {
        let rel = ((local_x - x0) / w).clamp(0.0, 1.0);
        let frac = if rtl { 1.0 - rel } else { rel };
        let idx = ((frac * count as f32).floor() as usize).min(count - 1);
        let sub_right = (frac * count as f32) - (idx as f32) >= 0.5;
        if let Some((off, gr)) = text[gs..ge].grapheme_indices(true).nth(idx) {
            let byte_offset = clamp_grapheme_boundary(
                text,
                gs + off + if sub_right { gr.len() } else { 0 },
            );
            return TextHitPosition {
                byte_offset,
                trailing: sub_right,
            };
        }
    }
    let right_half = local_x >= x0 + w * 0.5;
    let trailing = right_half != rtl;
    let byte_offset = clamp_grapheme_boundary(text, if trailing { ge } else { gs });
    TextHitPosition {
        byte_offset,
        trailing,
    }
}

#[inline]
fn run_byte_span(
    text: &str,
    line_base: usize,
    run: &cosmic_text::LayoutRun<'_>,
) -> (usize, usize) {
    if run.glyphs.is_empty() {
        let base = clamp_char_boundary(text, line_base);
        return (base, base);
    }
    let (mut min_s, mut max_e) = (usize::MAX, 0usize);
    for g in run.glyphs {
        min_s = min_s.min(g.start);
        max_e = max_e.max(g.end);
    }
    let s = clamp_char_boundary(text, line_base.saturating_add(min_s));
    let e = clamp_char_boundary(text, line_base.saturating_add(max_e)).max(s);
    (s, e)
}

#[inline]
fn run_edge_x(run: &cosmic_text::LayoutRun<'_>, leading: bool) -> f32 {
    let Some(edge) = (if leading {
        run.glyphs.iter().map(|g| g.start).min()
    } else {
        run.glyphs.iter().map(|g| g.end).max()
    }) else {
        return 0.0;
    };
    let Some((x0, x1, _, _, rtl)) = cluster_span_for(run.glyphs, |g| {
        if leading {
            g.start == edge
        } else {
            g.end == edge
        }
    }) else {
        return 0.0;
    };
    (if rtl == leading { x1 } else { x0 }).max(0.0)
}
