//! Cell-grid [`TextMeasurer`] sharing [`super::wrap::for_each_cell_line`] with the cell painter.

use nativeview_abi::{NodeId, NvTextParagraphView};
use nativeview_layout::{
    clamp_char_boundary, paragraph_runs, paragraph_text_str, CaretRect, StyledRange,
    TextCluster, TextHitPosition, TextLayout, TextLine, TextMeasurer, TextMetrics, TextStyle,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{TextAlign, WhiteSpace};
use unicode_segmentation::UnicodeSegmentation;

use crate::units::CellMetrics;

use super::width::grapheme_width;
use super::wrap::{align_offset, for_each_cell_line, WrapOptions};

/// Queries the active [`CellMetrics`] dynamically from `measurer` with zero heap allocations.
#[inline]
pub fn measure_cell_metrics(measurer: &dyn TextMeasurer) -> CellMetrics {
    if let Some((cw, ch)) = measurer.cell_grid_size() {
        return CellMetrics::new(cw, ch);
    }
    let style = TextStyle::<&str>::default();
    let (cw, ch) = measurer.measure("M", &style, None);
    CellMetrics::new(cw, ch)
}

/// Measures single-line display width in terminal columns of `text` using `measurer`'s active
/// [`CellMetrics`] and DEC mode 2027 grapheme width rules, with zero heap allocations.
#[inline]
pub fn measure_single_line_cols(measurer: &dyn TextMeasurer, text: &str) -> (usize, CellMetrics) {
    let metrics = measure_cell_metrics(measurer);
    if text.is_empty() {
        return (0, metrics);
    }
    let style = TextStyle::<&str> {
        white_space: WhiteSpace::NoWrap,
        ..TextStyle::default()
    };
    let (w, _) = measurer.measure(text, &style, None);
    let cols = if w.is_finite() && w > 0.0 {
        (w / metrics.cell_width).round() as usize
    } else {
        0
    };
    (cols, metrics)
}

/// Terminal cell-grid [`TextMeasurer`] returning exact multiples of [`CellMetrics`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellTextMeasurer {
    metrics: CellMetrics,
    mode_2027: bool,
}

impl Default for CellTextMeasurer {
    fn default() -> Self {
        Self::new(CellMetrics::default(), true)
    }
}

impl CellTextMeasurer {
    /// Creates a cell text measurer with `metrics` and Mode 2027 grapheme width flag.
    #[inline]
    pub const fn new(metrics: CellMetrics, mode_2027: bool) -> Self {
        Self { metrics, mode_2027 }
    }

    /// Returns the active [`CellMetrics`].
    #[inline]
    pub const fn metrics(self) -> CellMetrics {
        self.metrics
    }

    /// Returns whether DEC mode 2027 grapheme widths are active.
    #[inline]
    pub const fn mode_2027(self) -> bool {
        self.mode_2027
    }

    /// Each terminal text line occupies exactly one cell row (`self.metrics.cell_height`),
    /// matching [`crate::paint::CellReplaySink`] so layout, carets, and hit tests stay aligned.
    #[inline]
    fn row_height_for_style(self, _style: &TextStyle<&str>) -> f32 {
        self.metrics.cell_height
    }

    #[inline]
    fn max_cols_opt(self, max_width: Option<f32>) -> Option<usize> {
        max_width.map(|w| self.metrics.width_to_cols(w).max(1))
    }
}

impl TextMeasurer for CellTextMeasurer {
    #[inline]
    fn cell_grid_size(&self) -> Option<(f32, f32)> {
        Some((self.metrics.cell_width, self.metrics.cell_height))
    }

    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let m = self.measure_metrics(text, style, max_width);
        (m.width, m.height)
    }

    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        let row_h = self.row_height_for_style(style);
        if text.is_empty() {
            return TextMetrics {
                width: 0.0,
                height: row_h,
                first_baseline: row_h * 0.8,
                last_baseline: row_h * 0.8,
                line_count: 0,
            };
        }

        let opts = WrapOptions::from_style(style, self.max_cols_opt(max_width), self.mode_2027);
        let mut max_cols = 0usize;
        let mut line_count = 0u32;
        for_each_cell_line(text, opts, |line| {
            max_cols = max_cols.max(line.cols);
            line_count += 1;
        });

        let width = (max_cols as f32) * self.metrics.cell_width;
        let height = (line_count.max(1) as f32) * row_h;
        let first_baseline = row_h * 0.8;
        let last_baseline = ((line_count.max(1) - 1) as f32) * row_h + first_baseline;

        TextMetrics {
            width,
            height,
            first_baseline,
            last_baseline,
            line_count,
        }
    }

    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        let row_h = self.row_height_for_style(style);
        let target = clamp_char_boundary(text, byte_offset);
        if text.is_empty() {
            return CaretRect {
                x: 0.0,
                y: 0.0,
                width: self.metrics.cell_width,
                height: row_h,
            };
        }

        let max_cols = self.max_cols_opt(max_width);
        let box_cols = max_cols.unwrap_or(0);
        let opts = WrapOptions::from_style(style, max_cols, self.mode_2027);
        let mut found = None;
        let mut line_idx = 0usize;
        let mut last_line = (0usize, 0usize);

        for_each_cell_line(text, opts, |line| {
            let shift = align_offset(style.text_align, box_cols, line.cols);
            if found.is_none() && target >= line.byte_start && target <= line.byte_end {
                let prefix = &text[line.byte_start..target];
                let col: usize = prefix
                    .graphemes(true)
                    .map(|g| usize::from(grapheme_width(g, self.mode_2027)))
                    .sum();
                found = Some((shift + col, line_idx));
            }
            if line.byte_start <= target {
                last_line = (shift + line.cols, line_idx);
            }
            line_idx += 1;
        });

        let (col, row) = found.unwrap_or(last_line);
        CaretRect {
            x: (col as f32) * self.metrics.cell_width,
            y: (row as f32) * row_h,
            width: self.metrics.cell_width,
            height: row_h,
        }
    }

    fn text_layout(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        _ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        let height = self.row_height_for_style(style);
        let max_cols = self.max_cols_opt(max_width);
        let opts = WrapOptions::from_style(style, max_cols, self.mode_2027);
        let mut out = TextLayout {
            cells: true,
            ..TextLayout::default()
        };
        for_each_cell_line(text, opts, |line| {
            let first = out.clusters.len();
            let mut col = align_offset(style.text_align, max_cols.unwrap_or(0), line.cols);
            for (at, g) in line.text.grapheme_indices(true) {
                let cols = usize::from(grapheme_width(g, self.mode_2027));
                out.clusters.push(TextCluster {
                    start: line.byte_start + at,
                    end: line.byte_start + at + g.len(),
                    x: col as f32 * self.metrics.cell_width,
                    width: cols as f32 * self.metrics.cell_width,
                    rtl: false,
                });
                col += cols;
            }
            out.lines.push(TextLine {
                start: line.byte_start,
                end: line.byte_end,
                y: out.lines.len() as f32 * height,
                height,
                rtl: false,
                clusters: first..out.clusters.len(),
            });
        });
        if out.lines.is_empty() {
            return TextLayout::empty_cells(height);
        }
        out
    }

    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        if text.is_empty() {
            return TextHitPosition {
                byte_offset: 0,
                trailing: false,
            };
        }
        let row_h = self.row_height_for_style(style);
        let target_row = if local_y <= 0.0 || !local_y.is_finite() {
            0usize
        } else {
            (local_y / row_h).floor() as usize
        };
        let target_col_f = if local_x.is_finite() {
            (local_x / self.metrics.cell_width).max(0.0)
        } else {
            0.0
        };

        let max_cols = self.max_cols_opt(max_width);
        let box_cols = max_cols.unwrap_or(0);
        let opts = WrapOptions::from_style(style, max_cols, self.mode_2027);
        let mut best = None;
        let mut fallback_end = text.len();
        let mut row = 0usize;

        for_each_cell_line(text, opts, |line| {
            fallback_end = line.byte_end;
            if row == target_row {
                let shift = align_offset(style.text_align, box_cols, line.cols) as f32;
                let rel_col_f = (target_col_f - shift).max(0.0);
                let mut col = 0usize;
                for (gi, g) in line.text.grapheme_indices(true) {
                    let w = usize::from(grapheme_width(g, self.mode_2027)).max(1);
                    let mid = (col as f32) + (w as f32) * 0.5;
                    if rel_col_f <= mid {
                        best = Some(TextHitPosition {
                            byte_offset: line.byte_start + gi,
                            trailing: false,
                        });
                        break;
                    }
                    if rel_col_f < (col + w) as f32 {
                        best = Some(TextHitPosition {
                            byte_offset: line.byte_start + gi + g.len(),
                            trailing: true,
                        });
                        break;
                    }
                    col += w;
                }
                if best.is_none() {
                    best = Some(TextHitPosition {
                        byte_offset: line.byte_end,
                        trailing: true,
                    });
                }
            }
            row += 1;
        });

        best.unwrap_or(TextHitPosition {
            byte_offset: fallback_end,
            trailing: true,
        })
    }

    fn measure_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let text = paragraph_text_str(paragraph);
        if text.is_empty() {
            return (0.0, self.metrics.cell_height);
        }
        let opts = WrapOptions::from_paragraph(
            paragraph,
            self.max_cols_opt(max_width),
            self.mode_2027,
        );
        let mut max_cols = 0usize;
        let mut line_count = 0usize;
        for_each_cell_line(text, opts, |line| {
            max_cols = max_cols.max(line.cols);
            line_count += 1;
        });
        (
            (max_cols as f32) * self.metrics.cell_width,
            (line_count.max(1) as f32) * self.metrics.cell_height,
        )
    }

    fn hit_test_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        let text = paragraph_text_str(paragraph);
        let runs = paragraph_runs(paragraph);
        if text.is_empty() || runs.is_empty() {
            return None;
        }
        let target_row = if local_y < 0.0 || !local_y.is_finite() {
            return None;
        } else {
            (local_y / self.metrics.cell_height).floor() as usize
        };
        if local_x < 0.0 || !local_x.is_finite() {
            return None;
        }
        let target_col = (local_x / self.metrics.cell_width).floor() as usize;
        let max_cols = if box_width.is_finite() && box_width > 0.0 {
            Some(self.metrics.width_to_cols(box_width).max(1))
        } else {
            None
        };
        let box_cols = max_cols.unwrap_or(0);
        let text_align = TextAlign::from_word(u32::from(paragraph.text_align));
        let opts = WrapOptions::from_paragraph(paragraph, max_cols, self.mode_2027);
        let mut hit_byte = None;
        let mut row = 0usize;
        for_each_cell_line(text, opts, |line| {
            let shift = align_offset(text_align, box_cols, line.cols);
            if row == target_row && target_col >= shift && target_col < shift + line.cols {
                let rel_col = target_col - shift;
                let mut col = 0usize;
                for (gi, g) in line.text.grapheme_indices(true) {
                    let w = usize::from(grapheme_width(g, self.mode_2027)).max(1);
                    if rel_col < col + w {
                        hit_byte = Some(line.byte_start + gi);
                        break;
                    }
                    col += w;
                }
            }
            row += 1;
        });

        let byte = hit_byte?;
        for run in runs {
            let start = run.text_off.as_usize();
            let end = start.saturating_add(run.text_len.as_usize());
            if byte >= start && byte < end {
                return Some(run.node_id);
            }
        }
        None
    }

    fn paragraph_run_bounds(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        let text = paragraph_text_str(paragraph);
        let runs = paragraph_runs(paragraph);
        if text.is_empty() || runs.is_empty() {
            return None;
        }
        let max_cols = if box_width.is_finite() && box_width > 0.0 {
            Some(self.metrics.width_to_cols(box_width).max(1))
        } else {
            None
        };
        let box_cols = max_cols.unwrap_or(0);
        let text_align = TextAlign::from_word(u32::from(paragraph.text_align));
        let opts = WrapOptions::from_paragraph(paragraph, max_cols, self.mode_2027);

        let mut min_col = usize::MAX;
        let mut max_col = 0usize;
        let mut min_row = usize::MAX;
        let mut max_row = 0usize;
        let mut row = 0usize;
        let mut run_cursor = 0usize;

        for_each_cell_line(text, opts, |line| {
            let mut col = align_offset(text_align, box_cols, line.cols);
            for (gi, g) in line.text.grapheme_indices(true) {
                let w = usize::from(grapheme_width(g, self.mode_2027));
                let byte = line.byte_start + gi;
                while run_cursor < runs.len() {
                    let end = runs[run_cursor]
                        .text_off
                        .as_usize()
                        .saturating_add(runs[run_cursor].text_len.as_usize());
                    if byte < end {
                        break;
                    }
                    run_cursor += 1;
                }
                let mut belongs = false;
                let mut probe = run_cursor;
                while probe < runs.len() {
                    let run = &runs[probe];
                    let start = run.text_off.as_usize();
                    if byte < start {
                        break;
                    }
                    let end = start.saturating_add(run.text_len.as_usize());
                    if byte < end
                        && (run.node_id == target
                            || nativeview_engine::is_within_subtree(store, run.node_id, target))
                    {
                        belongs = true;
                        break;
                    }
                    probe += 1;
                }
                if belongs {
                    min_col = min_col.min(col);
                    max_col = max_col.max(col + w.max(1));
                    min_row = min_row.min(row);
                    max_row = max_row.max(row + 1);
                }
                col += w;
            }
            row += 1;
        });

        if min_col >= max_col || min_row >= max_row {
            return None;
        }
        Some((
            (min_col as f32) * self.metrics.cell_width,
            (min_row as f32) * self.metrics.cell_height,
            ((max_col - min_col) as f32) * self.metrics.cell_width,
            ((max_row - min_row) as f32) * self.metrics.cell_height,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_measurer_returns_exact_cell_multiples_and_caret() {
        let m = CellTextMeasurer::default(); // 8x16
        let style = TextStyle::<&str>::default();
        let (w, h) = m.measure("hello 世界", &style, None);
        // "hello " (6) + "世界" (4) = 10 cols -> 80 pt × 16 pt
        assert_eq!((w, h), (80.0, 16.0));

        // Wrap at 56 pt (7 cols): "hello" (5 cols) + "世界" (4 cols) -> 40 pt × 32 pt
        let (ww, wh) = m.measure("hello 世界", &style, Some(56.0));
        assert_eq!((ww, wh), (40.0, 32.0));

        // Caret at "界" (byte offset 9 in "hello 世界")
        let caret = m.caret_rect("hello 世界", &style, None, "hello 世".len());
        assert_eq!(caret.x, 8.0 * 8.0);
        assert_eq!(caret.y, 0.0);

        // Hit test at col 6.2 -> lands on "世" (byte 6)
        let hit = m.hit_test_offset("hello 世界", &style, None, 6.2 * 8.0, 4.0);
        assert_eq!(hit.byte_offset, 6);

        // Centered alignment shifts caret and hit test identically (10-col box, 4-col "test" -> shift 3).
        let centered = TextStyle::<&str> {
            text_align: TextAlign::Center,
            ..TextStyle::default()
        };
        let c0 = m.caret_rect("test", &centered, Some(80.0), 0);
        assert_eq!(c0.x, 3.0 * 8.0);
        let h_center = m.hit_test_offset("test", &centered, Some(80.0), 3.2 * 8.0, 4.0);
        assert_eq!(h_center.byte_offset, 0);
        let h_end = m.hit_test_offset("test", &centered, Some(80.0), 6.8 * 8.0, 4.0);
        assert_eq!(h_end.byte_offset, 4);
    }

    #[test]
    fn dynamic_measure_helpers_track_metrics_and_mode_2027() {
        let custom = CellMetrics::new(10.0, 20.0);
        let m_on = CellTextMeasurer::new(custom, true);
        let m_off = CellTextMeasurer::new(custom, false);
        assert_eq!(measure_cell_metrics(&m_on), custom);
        // Narrow base + ZWJ: width 2 under Mode 2027 vs width 1 when Mode 2027 is disabled.
        let zwj = "a\u{200d}";
        let (cols_on, metrics_on) = measure_single_line_cols(&m_on, zwj);
        let (cols_off, metrics_off) = measure_single_line_cols(&m_off, zwj);
        assert_eq!(metrics_on, custom);
        assert_eq!(metrics_off, custom);
        assert_eq!(cols_on, 2);
        assert_eq!(cols_off, 1);
    }
}
