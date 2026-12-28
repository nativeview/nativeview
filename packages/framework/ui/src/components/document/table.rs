//! Single-wrap multi-page table layout with `f64`-accumulated column weights, repeating headers,
//! orphan-header prevention, and automatic line-level splitting for oversized table rows.

use nativeview_abi::ColorRgba;

use super::layout::{HEADING_COLOR, Paginator, TABLE_BORDER_COLOR, TABLE_HEADER_BG};
use super::pdf::PdfFontSet;
use super::types::{PagePrimitive, PageTextAlign, PdfFont, finite_pos};
use super::wrap::wrap_text_lines_with_ttf;

pub(crate) const TABLE_FONT_SIZE: f32 = 9.5;
const TABLE_PAD_X: f32 = 5.0;
const TABLE_PAD_Y: f32 = 4.0;
const TABLE_LINE_HEIGHT: f32 = TABLE_FONT_SIZE * 1.35;

pub(crate) struct WrappedRow {
    cells: Vec<Vec<String>>,
    max_lines: usize,
    pub(crate) height: f32,
}

#[inline]
fn cell_inner_width(col_w: f32) -> f32 {
    (col_w - TABLE_PAD_X * 2.0).max(16.0)
}

pub(crate) fn compute_col_widths(content_w: f32, col_count: usize, weights: &[f32]) -> Vec<f32> {
    if col_count == 0 {
        return Vec::new();
    }
    let mut raw = Vec::with_capacity(col_count);
    let mut sum = 0.0_f64;
    for i in 0..col_count {
        let w = f64::from(weights.get(i).copied().map_or(1.0, |v| finite_pos(v, 1.0)));
        raw.push(w);
        sum += w;
    }
    let cw = f64::from(content_w);
    if sum > 0.0 && sum.is_finite() {
        raw.into_iter().map(|w| ((w / sum) * cw) as f32).collect()
    } else {
        let equal = (cw / col_count as f64) as f32;
        vec![equal; col_count]
    }
}

pub(crate) fn wrap_table_row(
    cells: &[String],
    col_widths: &[f32],
    font: PdfFont,
    font_size: f32,
    ttf_bytes: Option<&[u8]>,
) -> WrappedRow {
    let lh = font_size * 1.35;
    let mut wrapped = Vec::with_capacity(col_widths.len());
    let mut max_lines = 1usize;
    for (i, &w) in col_widths.iter().enumerate() {
        let text = cells.get(i).map_or("", String::as_str);
        let lines = wrap_text_lines_with_ttf(text, font, font_size, cell_inner_width(w), ttf_bytes);
        max_lines = max_lines.max(lines.len());
        wrapped.push(lines);
    }
    let height = max_lines as f32 * lh + TABLE_PAD_Y * 2.0;
    WrappedRow {
        cells: wrapped,
        max_lines,
        height,
    }
}

pub(crate) fn min_table_start_height(
    content_w: f32,
    content_h: f32,
    headers: &[String],
    rows: &[Vec<String>],
    col_weights: &[f32],
    fonts: &PdfFontSet,
) -> f32 {
    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return 0.0;
    }
    let widths = compute_col_widths(content_w, col_count, col_weights);
    let header_h = if headers.is_empty() {
        0.0
    } else {
        wrap_table_row(
            headers,
            &widths,
            PdfFont::SansBold,
            TABLE_FONT_SIZE,
            fonts.bytes_for(PdfFont::SansBold),
        )
        .height
    };
    let first_row_h = rows.first().map_or(0.0, |r| {
        wrap_table_row(
            r,
            &widths,
            PdfFont::Sans,
            TABLE_FONT_SIZE,
            fonts.bytes_for(PdfFont::Sans),
        )
        .height
    });
    (header_h + first_row_h).min(content_h)
}

impl Paginator<'_> {
    fn render_wrapped_row_slice(
        &mut self,
        row: &WrappedRow,
        line_start: usize,
        line_end: usize,
        col_widths: &[f32],
        font: PdfFont,
        fill: Option<ColorRgba>,
    ) {
        let count = line_end.saturating_sub(line_start).max(1);
        let slice_h = count as f32 * TABLE_LINE_HEIGHT + TABLE_PAD_Y * 2.0;

        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: self.cursor_y,
            width: self.cw,
            height: slice_h,
            fill,
            stroke: Some((TABLE_BORDER_COLOR, 0.5)),
        });
        let mut col_x = self.cx;
        for (i, &w) in col_widths.iter().enumerate() {
            if i > 0 {
                self.push_prim(PagePrimitive::Line {
                    x1: col_x,
                    y1: self.cursor_y,
                    x2: col_x,
                    y2: self.cursor_y + slice_h,
                    color: TABLE_BORDER_COLOR,
                    thickness: 0.5,
                });
            }
            if let Some(lines) = row.cells.get(i) {
                let text_w = cell_inner_width(w);
                for (offset, li) in (line_start..line_end).enumerate() {
                    if let Some(line) = lines.get(li) {
                        self.push_prim(PagePrimitive::Text {
                            x: col_x + TABLE_PAD_X,
                            y: self.cursor_y + TABLE_PAD_Y + offset as f32 * TABLE_LINE_HEIGHT,
                            width: text_w,
                            font,
                            font_size: TABLE_FONT_SIZE,
                            color: HEADING_COLOR,
                            align: PageTextAlign::Left,
                            text: line.clone(),
                        });
                    }
                }
            }
            col_x += w;
        }
        self.cursor_y += slice_h;
    }

    pub(crate) fn layout_table(
        &mut self,
        headers: &[String],
        rows: &[Vec<String>],
        col_weights: &[f32],
        repeat_header: bool,
    ) {
        let col_count = headers
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));
        if col_count == 0 {
            return;
        }
        let widths = compute_col_widths(self.cw, col_count, col_weights);
        let bold_ttf = self.fonts.bytes_for(PdfFont::SansBold);
        let sans_ttf = self.fonts.bytes_for(PdfFont::Sans);
        let header_wrapped = (!headers.is_empty()).then(|| {
            wrap_table_row(
                headers,
                &widths,
                PdfFont::SansBold,
                TABLE_FONT_SIZE,
                bold_ttf,
            )
        });
        let wrapped_rows: Vec<WrappedRow> = rows
            .iter()
            .map(|r| wrap_table_row(r, &widths, PdfFont::Sans, TABLE_FONT_SIZE, sans_ttf))
            .collect();

        let header_h = header_wrapped.as_ref().map_or(0.0, |h| h.height);
        let min_first_row_h = wrapped_rows
            .first()
            .map_or(0.0, |r| r.height.min(TABLE_LINE_HEIGHT + TABLE_PAD_Y * 2.0));
        if self.page_has_content() && self.remaining() < header_h + min_first_row_h {
            self.new_page();
        }

        let mut header_on_fresh_page = false;
        if let Some(ref hdr) = header_wrapped {
            let was_empty = !self.page_has_content();
            self.render_wrapped_row_slice(
                hdr,
                0,
                hdr.max_lines,
                &widths,
                PdfFont::SansBold,
                Some(TABLE_HEADER_BG),
            );
            header_on_fresh_page = was_empty;
        }

        for row in &wrapped_rows {
            // Normal row fits on current page?
            if row.height <= self.remaining() + 1e-3 {
                self.render_wrapped_row_slice(row, 0, row.max_lines, &widths, PdfFont::Sans, None);
                header_on_fresh_page = false;
                continue;
            }
            // Start a fresh page only if we haven't JUST emitted a lone header on a fresh page.
            let fits_below_fresh_header =
                row.height <= (self.ch - if repeat_header { header_h } else { 0.0 }) + 1e-3;
            if self.page_has_content() && !header_on_fresh_page && fits_below_fresh_header {
                self.new_page();
                if repeat_header && let Some(ref hdr) = header_wrapped {
                    self.render_wrapped_row_slice(
                        hdr,
                        0,
                        hdr.max_lines,
                        &widths,
                        PdfFont::SansBold,
                        Some(TABLE_HEADER_BG),
                    );
                }
                self.render_wrapped_row_slice(row, 0, row.max_lines, &widths, PdfFont::Sans, None);
                header_on_fresh_page = false;
                continue;
            }

            // Oversized row (or not enough room on current page): split line-by-line across pages
            // so it never overflows the footer or creates an orphaned header-only page.
            let mut line_cursor = 0usize;
            while line_cursor < row.max_lines {
                let min_slice = TABLE_LINE_HEIGHT + TABLE_PAD_Y * 2.0;
                if self.page_has_content() && !header_on_fresh_page && self.remaining() < min_slice
                {
                    self.new_page();
                    if repeat_header && let Some(ref hdr) = header_wrapped {
                        self.render_wrapped_row_slice(
                            hdr,
                            0,
                            hdr.max_lines,
                            &widths,
                            PdfFont::SansBold,
                            Some(TABLE_HEADER_BG),
                        );
                    }
                }
                let avail_lines = ((self.remaining() - TABLE_PAD_Y * 2.0 + 1e-3)
                    / TABLE_LINE_HEIGHT)
                    .floor()
                    .max(1.0) as usize;
                let end = (line_cursor + avail_lines).min(row.max_lines);
                self.render_wrapped_row_slice(row, line_cursor, end, &widths, PdfFont::Sans, None);
                header_on_fresh_page = false;
                line_cursor = end;
                if line_cursor < row.max_lines {
                    self.new_page();
                    if repeat_header && let Some(ref hdr) = header_wrapped {
                        self.render_wrapped_row_slice(
                            hdr,
                            0,
                            hdr.max_lines,
                            &widths,
                            PdfFont::SansBold,
                            Some(TABLE_HEADER_BG),
                        );
                        header_on_fresh_page = true;
                    }
                }
            }
        }
        self.cursor_y += 10.0;
    }
}
