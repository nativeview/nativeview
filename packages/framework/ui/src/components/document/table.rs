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
fn cell_padding(col_w: f32) -> f32 {
    TABLE_PAD_X.min((col_w - TABLE_FONT_SIZE).max(0.) * 0.5)
}

fn cell_inner_width(col_w: f32) -> f32 {
    col_w - cell_padding(col_w) * 2.
}

const ONE_LINE: f32 = TABLE_LINE_HEIGHT + 2. * TABLE_PAD_Y;

fn start_height(header: f32, row: f32, height: f32) -> f32 {
    if header + row <= height {
        header + row
    } else {
        (header + row.min(ONE_LINE)).min(height)
    }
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
    start_height(header_h, first_row_h, content_h)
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
                            x: col_x + cell_padding(w),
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
        let first = wrapped_rows.first().map_or(0.0, |row| row.height);
        if self.page_has_content()
            && self.remaining() + 1e-3 < start_height(header_h, first, self.ch)
        {
            self.new_page();
        }

        // A header too tall to leave one body line is rendered once, across as many
        // pages as needed. Repeating it would prevent progress on every new page.
        let repeat = header_wrapped
            .as_ref()
            .filter(|_| repeat_header && header_h + ONE_LINE <= self.ch);
        if let Some(header) = &header_wrapped {
            self.flow_row(header, &widths, true, None);
        }
        let fresh_capacity = self.ch - repeat.map_or(0., |h| h.height);
        for (index, row) in wrapped_rows.iter().enumerate() {
            if row.height > self.remaining() + 1e-3
                && row.height <= fresh_capacity + 1e-3
                && (index > 0 || header_wrapped.is_none())
                && self.page_has_content()
            {
                self.start_table_page(&widths, repeat);
            }
            self.flow_row(row, &widths, false, repeat);
        }
        self.cursor_y += 10.0;
    }

    fn start_table_page(&mut self, widths: &[f32], repeat: Option<&WrappedRow>) {
        self.new_page();
        if let Some(header) = repeat {
            self.render_wrapped_row_slice(
                header,
                0,
                header.max_lines,
                widths,
                PdfFont::SansBold,
                Some(TABLE_HEADER_BG),
            );
        }
    }

    fn flow_row(
        &mut self,
        row: &WrappedRow,
        widths: &[f32],
        header: bool,
        repeat: Option<&WrappedRow>,
    ) {
        let font = if header {
            PdfFont::SansBold
        } else {
            PdfFont::Sans
        };
        let fill = header.then_some(TABLE_HEADER_BG);
        let mut start = 0;
        while start < row.max_lines {
            if self.remaining() + 1e-3 < ONE_LINE {
                self.start_table_page(widths, repeat);
            }
            let capacity = ((self.remaining() - 2. * TABLE_PAD_Y + 1e-3) / TABLE_LINE_HEIGHT)
                .floor()
                .max(1.) as usize;
            let end = (start + capacity).min(row.max_lines);
            self.render_wrapped_row_slice(row, start, end, widths, font, fill);
            start = end;
        }
    }
}
