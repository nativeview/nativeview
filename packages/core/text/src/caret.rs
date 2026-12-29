//! Lines and character positions of styled HarfBuzz text buffers, and the caret and pointer hits
//! read from them.

use nativeview_layout::{
    CaretRect, HeuristicTextMeasurer, StyledRange, TextCluster, TextHitPosition, TextLayout,
    TextLine, TextMeasurer, TextStyle, clamp_char_boundary, paragraph_start_byte,
};

use crate::CosmicTextEngine;
use crate::cache::{line_height_for, sanitize_font_size};
use crate::font_source::{shape_styled_buffer, styled_wrap};

impl CosmicTextEngine {
    pub(crate) fn text_layout_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        if style.font_size == 0.0 {
            return TextLayout::empty(0.0);
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.text_layout(text, style, ranges, max_width);
        }
        let lh = line_height_of(style);
        if text.is_empty() {
            return TextLayout::empty(lh);
        }
        let out = self.with_shaped_text(text, style, ranges, max_width, |buffer| {
            read_layout(text, buffer, style.max_lines, lh)
        });
        if out.lines.is_empty() {
            return TextLayout::empty(lh);
        }
        out
    }

    /// Shapes `text` as [`TextMeasurer::text_layout`] does and lends the result: whoever paints it
    /// paints the letters where the layout says they are.
    pub fn with_shaped_text<R>(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
        read: impl FnOnce(&crate::ShapedText) -> R,
    ) -> R {
        let fs = sanitize_font_size(style.font_size);
        let lh = line_height_of(style);
        let (wrap_w, wrap, _) = styled_wrap(style, max_width);
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, style.font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer =
            shape_styled_buffer(
                &mut font_system,
                text,
                style,
                ranges,
                cosmic_text::Metrics::new(fs, lh),
                wrap_w,
                wrap,
            );
        drop(font_system);
        read(&buffer)
    }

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
        self.text_layout_styled(text, style, &[], max_width)
            .caret(text, byte_offset)
    }

    pub(crate) fn hit_test_offset_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        if text.is_empty() || style.font_size == 0.0 {
            return TextHitPosition::default();
        }
        self.text_layout_styled(text, style, &[], max_width)
            .hit(text, local_x, local_y)
    }
}

fn line_height_of(style: &TextStyle<&str>) -> f32 {
    style
        .line_height_points()
        .unwrap_or_else(|| line_height_for(sanitize_font_size(style.font_size)))
}

fn read_layout(text: &str, buffer: &crate::ShapedText, max_lines: u32, lh: f32) -> TextLayout {
    let mut out = TextLayout::default();
    let mut paragraph = None;
    let mut base = 0;
    for run in buffer.layout_runs() {
        if max_lines > 0 && out.lines.len() >= max_lines as usize {
            break;
        }
        let first = out.clusters.len();
        let wraps_on = paragraph == Some(run.line_i);
        if !wraps_on {
            paragraph = Some(run.line_i);
            base = paragraph_start_byte(text, run.line_i);
        }
        push_clusters(text, base, run.glyphs, &mut out.clusters);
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
            height: run.line_height.max(lh),
            rtl: run.rtl,
            clusters: first..out.clusters.len(),
        });
    }
    out
}

/// Adds the clusters of one visual line in the order of the text. Glyphs of one cluster (a letter
/// and its marks) count as one; marks without an advance do not widen it.
fn push_clusters(
    text: &str,
    base: usize,
    glyphs: &[cosmic_text::LayoutGlyph],
    out: &mut Vec<TextCluster>,
) {
    let first = out.len();
    for g in glyphs {
        let start = clamp_char_boundary(text, base + g.start);
        let end = clamp_char_boundary(text, base + g.end).max(start);
        let (x, width) = (g.x, g.w.max(0.0));
        match out[first..].last_mut() {
            Some(c) if c.start == start && c.end == end => {
                if c.width == 0.0 {
                    (c.x, c.width) = (x, width);
                } else if width > 0.0 {
                    let right = (c.x + c.width).max(x + width);
                    c.x = c.x.min(x);
                    c.width = right - c.x;
                }
            }
            _ => out.push(TextCluster {
                start,
                end,
                x,
                width,
                rtl: g.level.is_rtl(),
            }),
        }
    }
    out[first..].sort_by_key(|c| c.start);
}
