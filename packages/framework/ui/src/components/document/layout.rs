//! Deterministic document pagination engine ([`paginate_document`], [`wrap_text_lines`],
//! [`estimate_text_width`]) with widow/orphan line control, `keep_with_next` headings, repeating
//! multi-page table headers, atomic callouts, and 2-pass `{page}`/`{total}` running headers &
//! footers.

use nativeview_abi::ColorRgba;

use super::types::{
    finite_non_neg, finite_pos, DocumentBlock, DocumentSpec, PagePrimitive, PageSpec,
    PageTextAlign, PaginatedDocument, PaginatedPage, PdfFont,
};

const HEADING_COLOR: ColorRgba = ColorRgba::rgb(15, 23, 42);
const MUTED_COLOR: ColorRgba = ColorRgba::rgb(100, 116, 139);
const TABLE_HEADER_BG: ColorRgba = ColorRgba::rgb(241, 245, 249);
const TABLE_BORDER_COLOR: ColorRgba = ColorRgba::rgb(203, 213, 225);

/// Estimates rendered horizontal advance width (in points) of `text` in `font` at `font_size`.
#[inline]
pub fn estimate_text_width(text: &str, font: PdfFont, font_size: f32) -> f32 {
    let size = finite_pos(font_size, 10.5);
    if matches!(font, PdfFont::Mono) {
        return text.chars().count() as f32 * size * 0.60;
    }
    let scale = if matches!(font, PdfFont::SansBold) { 1.05 } else { 1.0 };
    let mut units = 0.0_f32;
    for ch in text.chars() {
        let adv = match ch {
            ' ' => 0.28,
            'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' => 0.28,
            'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => 0.36,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.80,
            'A'..='Z' => 0.64,
            _ if !ch.is_ascii() => 0.62,
            _ => 0.52,
        };
        units += adv;
    }
    units * size * scale
}

/// Word-wraps `text` cleanly into lines fitting within `max_width` points, preserving explicit `\n`
/// newlines and safely splitting overly long single words at UTF-8 character boundaries.
pub fn wrap_text_lines(text: &str, font: PdfFont, font_size: f32, max_width: f32) -> Vec<String> {
    let limit = finite_pos(max_width, 72.0);
    let mut out = Vec::new();
    for raw_line in text.split('\n') {
        let trimmed_cr = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if trimmed_cr.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in trimmed_cr.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if estimate_text_width(&candidate, font, font_size) <= limit {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            if estimate_text_width(word, font, font_size) <= limit {
                current.push_str(word);
            } else {
                // Hard-break an overly long token at valid UTF-8 char boundaries.
                let mut chunk = String::new();
                for ch in word.chars() {
                    let next_len = chunk.len();
                    chunk.push(ch);
                    if estimate_text_width(&chunk, font, font_size) > limit && next_len > 0 {
                        let popped = chunk.pop();
                        out.push(std::mem::take(&mut chunk));
                        if let Some(c) = popped {
                            chunk.push(c);
                        }
                    }
                }
                current = chunk;
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[inline]
fn heading_metrics(level: u8) -> (f32, f32, f32) {
    // Returns (font_size, space_before, space_after).
    match level {
        1 => (20.0, 4.0, 10.0),
        2 => (16.0, 12.0, 8.0),
        3 => (13.5, 10.0, 6.0),
        4 => (12.0, 8.0, 5.0),
        5 => (11.0, 6.0, 4.0),
        _ => (10.0, 6.0, 4.0),
    }
}

struct Paginator {
    spec: PageSpec,
    pw: f32,
    ph: f32,
    cx: f32,
    cy: f32,
    cw: f32,
    ch: f32,
    pages: Vec<PaginatedPage>,
    cursor_y: f32,
}

impl Paginator {
    fn new(spec: PageSpec) -> Self {
        let (pw, ph) = spec.sanitized_size();
        let (cx, cy, cw, ch) = spec.content_rect();
        let first = PaginatedPage {
            index: 0,
            width_pt: pw,
            height_pt: ph,
            primitives: Vec::new(),
        };
        Self {
            spec,
            pw,
            ph,
            cx,
            cy,
            cw,
            ch,
            pages: vec![first],
            cursor_y: cy,
        }
    }

    #[inline]
    fn bottom(&self) -> f32 {
        self.cy + self.ch
    }

    #[inline]
    fn remaining(&self) -> f32 {
        (self.bottom() - self.cursor_y).max(0.0)
    }

    #[inline]
    fn page_has_content(&self) -> bool {
        self.cursor_y > self.cy + 0.5
    }

    fn new_page(&mut self) {
        let idx = self.pages.len();
        self.pages.push(PaginatedPage {
            index: idx,
            width_pt: self.pw,
            height_pt: self.ph,
            primitives: Vec::new(),
        });
        self.cursor_y = self.cy;
    }

    #[inline]
    fn push_prim(&mut self, prim: PagePrimitive) {
        if let Some(page) = self.pages.last_mut() {
            page.primitives.push(prim);
        }
    }

    fn min_following_height(&self, next: Option<&DocumentBlock>) -> f32 {
        let Some(blk) = next else {
            return 0.0;
        };
        match blk {
            DocumentBlock::Heading { level, .. } => {
                let (fs, _, sa) = heading_metrics(*level);
                fs * 1.3 + sa
            }
            DocumentBlock::Paragraph {
                text,
                font,
                font_size,
                line_height,
                ..
            } => {
                let fs = finite_pos(*font_size, 10.5);
                let lh = fs * finite_pos(*line_height, 1.45).max(1.0);
                let lines = wrap_text_lines(text, *font, fs, self.cw).len();
                let o = self.spec.orphans.max(1) as usize;
                let w = self.spec.widows.max(1) as usize;
                // A paragraph with fewer than `orphans + widows` lines cannot split cleanly,
                // so `keep_with_next` must reserve the full paragraph height.
                let min_lines = if lines < o + w { lines } else { o };
                lh * (min_lines as f32)
            }
            DocumentBlock::Rule { thickness, .. } => finite_pos(*thickness, 0.75) + 4.0,
            DocumentBlock::Table { .. } => 44.0,
            DocumentBlock::Callout { .. } => 48.0,
            DocumentBlock::PageBreak => 0.0,
        }
    }

    fn layout_paragraph(
        &mut self,
        text: &str,
        font: PdfFont,
        font_size: f32,
        line_height: f32,
        color: ColorRgba,
        space_after: f32,
    ) {
        let fs = finite_pos(font_size, 10.5);
        let lh = fs * finite_pos(line_height, 1.45).max(1.0);
        let sa = finite_non_neg(space_after, 8.0);
        let lines = wrap_text_lines(text, font, fs, self.cw);
        let orphans = self.spec.orphans.max(1) as usize;
        let widows = self.spec.widows.max(1) as usize;

        let mut start = 0usize;
        while start < lines.len() {
            let rem_lines = lines.len() - start;
            let avail = (self.remaining() / lh).floor().max(0.0) as usize;

            if rem_lines <= avail {
                for line in &lines[start..] {
                    self.push_prim(PagePrimitive::Text {
                        x: self.cx,
                        y: self.cursor_y,
                        width: self.cw,
                        font,
                        font_size: fs,
                        color,
                        align: PageTextAlign::Left,
                        text: line.clone(),
                    });
                    self.cursor_y += lh;
                }
                self.cursor_y += sa;
                break;
            }

            // Need to split or push to the next page honoring orphan & widow counts.
            if avail < orphans && self.page_has_content() {
                self.new_page();
                continue;
            }
            let mut take = avail.max(1).min(rem_lines);
            let left_after = rem_lines - take;
            if left_after > 0 && left_after < widows {
                let pull = widows - left_after;
                if take > pull && (take - pull) >= orphans {
                    take -= pull;
                } else if self.page_has_content() {
                    self.new_page();
                    continue;
                }
            }
            for line in &lines[start..start + take] {
                self.push_prim(PagePrimitive::Text {
                    x: self.cx,
                    y: self.cursor_y,
                    width: self.cw,
                    font,
                    font_size: fs,
                    color,
                    align: PageTextAlign::Left,
                    text: line.clone(),
                });
                self.cursor_y += lh;
            }
            start += take;
            if start < lines.len() {
                self.new_page();
            } else {
                self.cursor_y += sa;
            }
        }
    }

    fn compute_col_widths(&self, col_count: usize, weights: &[f32]) -> Vec<f32> {
        if col_count == 0 {
            return Vec::new();
        }
        let mut raw = Vec::with_capacity(col_count);
        let mut sum = 0.0_f32;
        for i in 0..col_count {
            let w = weights.get(i).copied().map_or(1.0, |v| finite_pos(v, 1.0));
            raw.push(w);
            sum += w;
        }
        let inv = if sum > 0.0 { self.cw / sum } else { self.cw / col_count as f32 };
        raw.into_iter().map(|w| w * inv).collect()
    }

    fn render_table_row(
        &mut self,
        cells: &[String],
        col_widths: &[f32],
        font: PdfFont,
        font_size: f32,
        fill: Option<ColorRgba>,
    ) {
        let pad_x = 5.0_f32;
        let pad_y = 4.0_f32;
        let lh = font_size * 1.35;
        let mut wrapped: Vec<Vec<String>> = Vec::with_capacity(col_widths.len());
        let mut max_lines = 1usize;
        for (i, &w) in col_widths.iter().enumerate() {
            let text = cells.get(i).map_or("", String::as_str);
            let lines = wrap_text_lines(text, font, font_size, (w - pad_x * 2.0).max(16.0));
            max_lines = max_lines.max(lines.len());
            wrapped.push(lines);
        }
        let row_h = max_lines as f32 * lh + pad_y * 2.0;

        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: self.cursor_y,
            width: self.cw,
            height: row_h,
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
                    y2: self.cursor_y + row_h,
                    color: TABLE_BORDER_COLOR,
                    thickness: 0.5,
                });
            }
            if let Some(lines) = wrapped.get(i) {
                for (li, line) in lines.iter().enumerate() {
                    self.push_prim(PagePrimitive::Text {
                        x: col_x + pad_x,
                        y: self.cursor_y + pad_y + li as f32 * lh,
                        width: (w - pad_x * 2.0).max(12.0),
                        font,
                        font_size,
                        color: HEADING_COLOR,
                        align: PageTextAlign::Left,
                        text: line.clone(),
                    });
                }
            }
            col_x += w;
        }
        self.cursor_y += row_h;
    }

    fn measure_table_row_height(&self, cells: &[String], col_widths: &[f32], font: PdfFont, fs: f32) -> f32 {
        let lh = fs * 1.35;
        let mut max_lines = 1usize;
        for (i, &w) in col_widths.iter().enumerate() {
            let text = cells.get(i).map_or("", String::as_str);
            let lines = wrap_text_lines(text, font, fs, (w - 10.0).max(16.0));
            max_lines = max_lines.max(lines.len());
        }
        max_lines as f32 * lh + 8.0
    }

    fn layout_table(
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
        let widths = self.compute_col_widths(col_count, col_weights);
        let fs = 9.5_f32;
        let header_h = if headers.is_empty() {
            0.0
        } else {
            self.measure_table_row_height(headers, &widths, PdfFont::SansBold, fs)
        };
        let first_row_h = rows
            .first()
            .map_or(0.0, |r| self.measure_table_row_height(r, &widths, PdfFont::Sans, fs));
        if self.page_has_content() && self.remaining() < header_h + first_row_h {
            self.new_page();
        }
        if !headers.is_empty() {
            self.render_table_row(headers, &widths, PdfFont::SansBold, fs, Some(TABLE_HEADER_BG));
        }
        for row in rows {
            let rh = self.measure_table_row_height(row, &widths, PdfFont::Sans, fs);
            if self.page_has_content() && self.remaining() < rh {
                self.new_page();
                if repeat_header && !headers.is_empty() {
                    self.render_table_row(
                        headers,
                        &widths,
                        PdfFont::SansBold,
                        fs,
                        Some(TABLE_HEADER_BG),
                    );
                }
            }
            self.render_table_row(row, &widths, PdfFont::Sans, fs, None);
        }
        self.cursor_y += 10.0;
    }

    fn layout_callout(&mut self, title: &str, body: &str, accent: ColorRgba, bg: ColorRgba) {
        let pad = 10.0_f32;
        let inner_w = (self.cw - pad * 2.0 - 4.0).max(24.0);
        let title_lines = wrap_text_lines(title, PdfFont::SansBold, 10.5, inner_w);
        let body_lines = wrap_text_lines(body, PdfFont::Sans, 9.5, inner_w);
        let title_lh = 14.5_f32;
        let body_lh = 13.5_f32;
        let box_h = pad * 2.0
            + title_lines.len() as f32 * title_lh
            + 3.0
            + body_lines.len() as f32 * body_lh;

        if self.page_has_content() && self.remaining() < box_h {
            self.new_page();
        }
        let top = self.cursor_y;
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: self.cw,
            height: box_h,
            fill: Some(bg),
            stroke: Some((TABLE_BORDER_COLOR, 0.5)),
        });
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: 3.5,
            height: box_h,
            fill: Some(accent),
            stroke: None,
        });
        let mut y = top + pad;
        for line in title_lines {
            self.push_prim(PagePrimitive::Text {
                x: self.cx + pad + 4.0,
                y,
                width: inner_w,
                font: PdfFont::SansBold,
                font_size: 10.5,
                color: HEADING_COLOR,
                align: PageTextAlign::Left,
                text: line,
            });
            y += title_lh;
        }
        y += 3.0;
        for line in body_lines {
            self.push_prim(PagePrimitive::Text {
                x: self.cx + pad + 4.0,
                y,
                width: inner_w,
                font: PdfFont::Sans,
                font_size: 9.5,
                color: HEADING_COLOR,
                align: PageTextAlign::Left,
                text: line,
            });
            y += body_lh;
        }
        self.cursor_y = top + box_h + 10.0;
    }

    fn apply_running_chrome(&mut self, header: Option<&str>, footer: Option<&str>) {
        let total = self.pages.len();
        let mt = finite_non_neg(self.spec.margins.top, 54.0).min(self.ph * 0.35);
        let mb = finite_non_neg(self.spec.margins.bottom, 54.0).min(self.ph * 0.35);
        let fh = finite_non_neg(self.spec.footer_height_pt, 20.0).min(self.ph * 0.15);

        for page in &mut self.pages {
            let page_num = (page.index + 1).to_string();
            let total_str = total.to_string();
            if let Some(tpl) = header {
                let text = tpl.replace("{page}", &page_num).replace("{total}", &total_str);
                page.primitives.push(PagePrimitive::Text {
                    x: self.cx,
                    y: (mt * 0.55).max(10.0),
                    width: self.cw,
                    font: PdfFont::Sans,
                    font_size: 8.5,
                    color: MUTED_COLOR,
                    align: PageTextAlign::Right,
                    text,
                });
            }
            if let Some(tpl) = footer {
                let text = tpl.replace("{page}", &page_num).replace("{total}", &total_str);
                page.primitives.push(PagePrimitive::Text {
                    x: self.cx,
                    y: (self.ph - mb - fh * 0.45).max(self.cy + self.ch + 4.0),
                    width: self.cw,
                    font: PdfFont::Sans,
                    font_size: 8.5,
                    color: MUTED_COLOR,
                    align: PageTextAlign::Center,
                    text,
                });
            }
        }
    }
}

/// Paginates `spec` into a deterministic sequence of [`PaginatedPage`]s honoring page margins,
/// widow/orphan rules, `keep_with_next` headings, repeating multi-page table headers, and running
/// `{page}`/`{total}` headers & footers.
pub fn paginate_document(spec: &DocumentSpec) -> PaginatedDocument {
    let mut p = Paginator::new(spec.page);

    for (idx, block) in spec.blocks.iter().enumerate() {
        match block {
            DocumentBlock::Heading {
                level,
                text,
                keep_with_next,
            } => {
                let (fs, sb, sa) = heading_metrics(*level);
                let lh = fs * 1.3;
                let lines = wrap_text_lines(text, PdfFont::SansBold, fs, p.cw);
                let heading_h = lines.len() as f32 * lh + sa;
                let extra_before = if p.page_has_content() { sb } else { 0.0 };
                let lookahead = if *keep_with_next {
                    p.min_following_height(spec.blocks.get(idx + 1))
                } else {
                    0.0
                };
                if p.page_has_content() && p.remaining() < extra_before + heading_h + lookahead {
                    p.new_page();
                } else {
                    p.cursor_y += extra_before;
                }
                for line in lines {
                    if p.page_has_content() && p.remaining() < lh {
                        p.new_page();
                    }
                    p.push_prim(PagePrimitive::Text {
                        x: p.cx,
                        y: p.cursor_y,
                        width: p.cw,
                        font: PdfFont::SansBold,
                        font_size: fs,
                        color: HEADING_COLOR,
                        align: PageTextAlign::Left,
                        text: line,
                    });
                    p.cursor_y += lh;
                }
                p.cursor_y += sa;
            }
            DocumentBlock::Paragraph {
                text,
                font,
                font_size,
                line_height,
                color,
                space_after,
            } => p.layout_paragraph(text, *font, *font_size, *line_height, *color, *space_after),
            DocumentBlock::Rule {
                thickness,
                color,
                space_after,
            } => {
                let th = finite_pos(*thickness, 0.75);
                let sa = finite_non_neg(*space_after, 10.0);
                if p.page_has_content() && p.remaining() < th + 4.0 {
                    p.new_page();
                }
                let y = p.cursor_y + th * 0.5;
                p.push_prim(PagePrimitive::Line {
                    x1: p.cx,
                    y1: y,
                    x2: p.cx + p.cw,
                    y2: y,
                    color: *color,
                    thickness: th,
                });
                p.cursor_y += th + sa;
            }
            DocumentBlock::Table {
                headers,
                rows,
                col_weights,
                repeat_header,
            } => p.layout_table(headers, rows, col_weights, *repeat_header),
            DocumentBlock::Callout {
                title,
                body,
                accent,
                background,
            } => p.layout_callout(title, body, *accent, *background),
            DocumentBlock::PageBreak => {
                if p.page_has_content() {
                    p.new_page();
                }
            }
        }
    }

    p.apply_running_chrome(
        spec.header_template.as_deref(),
        spec.footer_template.as_deref(),
    );

    PaginatedDocument {
        title: spec.title.clone(),
        author: spec.author.clone(),
        pages: p.pages,
    }
}
