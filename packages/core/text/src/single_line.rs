//! Single-line UAX #29 visual grapheme cluster shaping, [`TextMeasurer`] trait implementation,
//! and [`MemoryTrimParticipant`] integration for [`CosmicTextEngine`].

use cosmic_text::{Buffer, Family, Metrics, Shaping, Style, Wrap};
use nativeview_engine::editing::{
    clamp_grapheme_boundary, next_grapheme_boundary, ShapedLineLayout, VisualGraphemeCluster,
};
use nativeview_layout::{
    CaretRect, StyledRange, TextHitPosition, TextLayout, TextMeasurer, TextMetrics, TextStyle,
};
use nativeview_resources::{MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant};
use unicode_segmentation::UnicodeSegmentation;

use crate::bitmap_font::BitmapFontTextMeasurer;
use crate::cache::{line_height_for, sanitize_font_size, sanitize_font_weight};
use crate::CosmicTextEngine;

impl CosmicTextEngine {
    /// Shapes a single line of text with full HarfBuzz + Unicode BiDi run ordering and returns
    /// visual left-to-right UAX #29 grapheme cluster geometry.
    pub fn shape_single_line(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
    ) -> ShapedLineLayout {
        if text.is_empty() {
            return ShapedLineLayout {
                rtl: false,
                line_width: 0.0,
                clusters: Vec::new(),
            };
        }

        let fs = sanitize_font_size(font_size);
        let weight = sanitize_font_weight(font_weight);

        if !self.has_system_fonts() {
            return shape_single_line_bitmap_fallback(text, fs);
        }

        let lh = line_height_for(fs);

        let (rtl, mut line_width, raw_clusters) = {
            let mut font_system = self.lock_font_system();
            if font_system.ensure_fonts_for_text(text, "") {
                self.sync_loaded_font_count(&font_system);
            }
            let mut buffer = Buffer::new_empty(Metrics::new(fs, lh));
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, None);
            let attrs = font_system.attrs(Family::SansSerif, weight, Style::Normal);
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            let buffer = crate::ShapedText::plain(buffer, &mut font_system);

            let Some(run) = buffer.layout_runs().next() else {
                return shape_single_line_bitmap_fallback(text, fs);
            };

            let mut out: Vec<VisualGraphemeCluster> = Vec::with_capacity(run.glyphs.len());
            let push_or_merge = |out: &mut Vec<VisualGraphemeCluster>,
                                 byte_start: usize,
                                 byte_end: usize,
                                 x0: f32,
                                 x1: f32,
                                 is_rtl: bool| {
                if let Some(existing) = out
                    .iter_mut()
                    .find(|c| c.byte_start == byte_start && c.byte_end == byte_end)
                {
                    if x1 > x0 {
                        if existing.x_right <= existing.x_left {
                            existing.x_left = x0;
                            existing.x_right = x1;
                        } else {
                            existing.x_left = existing.x_left.min(x0);
                            existing.x_right = existing.x_right.max(x1);
                        }
                    }
                } else {
                    out.push(VisualGraphemeCluster {
                        byte_start,
                        byte_end,
                        x_left: x0,
                        x_right: x1,
                        is_rtl,
                    });
                }
            };
            for glyph in run.glyphs {
                let g_start = glyph.start.min(text.len());
                let g_end = glyph.end.min(text.len()).max(g_start);
                let gr_start = clamp_grapheme_boundary(text, g_start);
                let mut gr_end = clamp_grapheme_boundary(text, g_end);
                if gr_end < g_end || (gr_end == gr_start && gr_start < text.len()) {
                    gr_end = next_grapheme_boundary(text, gr_end);
                }

                let is_rtl = glyph.level.is_rtl();
                let gx0 = glyph.x;
                let gx1 = glyph.x + glyph.w.max(0.0);
                let slice = &text[gr_start..gr_end];
                let sub_count = slice.graphemes(true).count();

                if sub_count <= 1 {
                    push_or_merge(&mut out, gr_start, gr_end, gx0, gx1, is_rtl);
                } else {
                    let step = (gx1 - gx0) / (sub_count as f32);
                    for (slot, (off, g)) in slice.grapheme_indices(true).enumerate() {
                        let c_start = gr_start + off;
                        let c_end = c_start + g.len();
                        let (cx0, cx1) = if is_rtl {
                            let right = gx1 - (slot as f32) * step;
                            (right - step, right)
                        } else {
                            let left = gx0 + (slot as f32) * step;
                            (left, left + step)
                        };
                        push_or_merge(&mut out, c_start, c_end, cx0, cx1, is_rtl);
                    }
                }
            }

            (run.rtl, run.line_w, out)
        };

        let mut clusters = raw_clusters;
        clusters.sort_by(|a, b| a.x_left.total_cmp(&b.x_left));

        if clusters
            .iter()
            .any(|c| &text[c.byte_start..c.byte_end] == " " && (c.x_right - c.x_left) <= 0.01)
        {
            let space_w = (self.measure_text_uncached("a a", fs, weight, None).0
                - self.measure_text_uncached("aa", fs, weight, None).0)
                .max(fs * 0.28);
            for c in &mut clusters {
                if &text[c.byte_start..c.byte_end] == " " && (c.x_right - c.x_left) <= 0.01 {
                    c.x_right = c.x_left + space_w;
                }
            }
        }
        for c in &clusters {
            line_width = line_width.max(c.x_right);
        }

        ShapedLineLayout {
            rtl,
            line_width,
            clusters,
        }
    }
}

impl MemoryTrimParticipant for CosmicTextEngine {
    fn name(&self) -> &'static str {
        "cosmic-text-engine"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        CosmicTextEngine::trim_memory(self, level)
    }
}

/// Measures with the unified cached HarfBuzz pipeline so `measure` and `measure_metrics` never diverge.
impl TextMeasurer for CosmicTextEngine {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let m = self.measure_metrics_styled(text, style, max_width);
        (m.width, m.height)
    }

    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        self.measure_metrics_styled(text, style, max_width)
    }

    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        self.caret_rect_styled(text, style, max_width, byte_offset)
    }

    fn text_layout(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        self.text_layout_styled(text, style, ranges, max_width)
    }

    #[inline]
    fn font_epoch(&self) -> u64 {
        CosmicTextEngine::font_epoch(self)
    }

    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        self.hit_test_offset_styled(text, style, max_width, local_x, local_y)
    }

    fn measure_paragraph(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_paragraph_view(view, max_width)
    }

    fn measure_paragraph_with_baseline(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
        _layout_hash: Option<u64>,
    ) -> (f32, f32, Option<f32>) {
        self.measure_paragraph_view_with_baseline(view, max_width)
    }

    fn layout_paragraph_placeholders(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<nativeview_layout::PlaceholderLayout>,
    ) -> (f32, f32) {
        self.layout_placeholder_paragraph(view, max_width, out)
    }

    fn hit_test_paragraph(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<nativeview_abi::NodeId> {
        self.hit_test_paragraph_view(view, box_width, local_x, local_y)
    }

    fn paragraph_run_bounds(
        &self,
        view: &nativeview_abi::NvTextParagraphView,
        box_width: f32,
        target: nativeview_abi::NodeId,
        store: &nativeview_store::NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        if let Some(r) = self.inline_node_bounds(view, box_width, target, store) {
            return Some((r.x, r.y, r.width, r.height));
        }
        nativeview_layout::heuristic_paragraph_run_bounds(view, box_width, target, store)
    }

    fn move_caret_visual(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        caret: usize,
        delta: i32,
    ) -> usize {
        let shaped = self.shape_single_line(text, style.font_size, style.font_weight);
        shaped.move_caret_visual(text, caret, delta)
    }
}

fn shape_single_line_bitmap_fallback(text: &str, font_size: f32) -> ShapedLineLayout {
    let mut clusters = Vec::new();
    let mut x = 0.0f32;
    let space_w = (font_size * 0.35).max(3.0);
    for (idx, g) in text.grapheme_indices(true) {
        let w = if g == " " {
            space_w
        } else {
            BitmapFontTextMeasurer
                .measure_text(g, font_size, None)
                .0
                .max(space_w)
        };
        clusters.push(VisualGraphemeCluster {
            byte_start: idx,
            byte_end: idx + g.len(),
            x_left: x,
            x_right: x + w,
            is_rtl: false,
        });
        x += w;
    }
    ShapedLineLayout {
        rtl: false,
        line_width: x,
        clusters,
    }
}
