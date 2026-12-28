//! Deterministic document pagination engine ([`paginate_document`]) with widow/orphan line
//! control, chained `keep_with_next` headings, repeating multi-page table headers, splittable
//! oversized callouts, and 2-pass `{page}`/`{total}` running headers & footers.

use nativeview_abi::ColorRgba;

use crate::Theme;

use super::pdf::PdfFontSet;
use super::table::min_table_start_height;
use super::types::{
    DocumentBlock, DocumentSpec, PagePrimitive, PageSpec, PageTextAlign, PaginatedDocument,
    PaginatedPage, PdfFont, finite_non_neg, finite_pos,
};
use super::wrap::wrap_text_lines_with_ttf;

pub(crate) const HEADING_COLOR: ColorRgba = Theme::LIGHT.text.primary;
pub(crate) const MUTED_COLOR: ColorRgba = Theme::LIGHT.text.secondary;
pub(crate) const TABLE_HEADER_BG: ColorRgba = Theme::LIGHT.surface.subtle;
pub(crate) const TABLE_BORDER_COLOR: ColorRgba = Theme::LIGHT.border.strong;

const CALLOUT_PAD: f32 = 10.0;
const CALLOUT_TITLE_LH: f32 = 14.5;
const CALLOUT_BODY_LH: f32 = 13.5;
const MAX_KEEP_WITH_NEXT_DEPTH: u8 = 8;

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

pub(crate) struct Paginator<'a> {
    pub(crate) spec: PageSpec,
    pub(crate) fonts: &'a PdfFontSet,
    pub(crate) pw: f32,
    pub(crate) ph: f32,
    pub(crate) cx: f32,
    pub(crate) cy: f32,
    pub(crate) cw: f32,
    pub(crate) ch: f32,
    pub(crate) pages: Vec<PaginatedPage>,
    pub(crate) cursor_y: f32,
}

impl<'a> Paginator<'a> {
    fn new(spec: PageSpec, fonts: &'a PdfFontSet) -> Self {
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
            fonts,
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
    pub(crate) fn wrap(
        &self,
        text: &str,
        font: PdfFont,
        font_size: f32,
        max_w: f32,
    ) -> Vec<String> {
        wrap_text_lines_with_ttf(text, font, font_size, max_w, self.fonts.bytes_for(font))
    }

    #[inline]
    pub(crate) fn bottom(&self) -> f32 {
        self.cy + self.ch
    }

    #[inline]
    pub(crate) fn remaining(&self) -> f32 {
        (self.bottom() - self.cursor_y).max(0.0)
    }

    #[inline]
    pub(crate) fn page_has_content(&self) -> bool {
        self.pages.last().is_some_and(|p| !p.primitives.is_empty())
    }

    pub(crate) fn new_page(&mut self) {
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
    pub(crate) fn push_prim(&mut self, prim: PagePrimitive) {
        if let Some(page) = self.pages.last_mut() {
            page.primitives.push(prim);
        }
    }

    fn measure_callout_height(&self, title: &str, body: &str) -> f32 {
        let inner_w = (self.cw - CALLOUT_PAD * 2.0 - 4.0).max(24.0);
        let title_lines = self.wrap(title, PdfFont::SansBold, 10.5, inner_w);
        let body_lines = self.wrap(body, PdfFont::Sans, 9.5, inner_w);
        CALLOUT_PAD * 2.0
            + title_lines.len() as f32 * CALLOUT_TITLE_LH
            + 3.0
            + body_lines.len() as f32 * CALLOUT_BODY_LH
    }

    fn min_following_height(&self, blocks: &[DocumentBlock], idx: usize, depth: u8) -> f32 {
        if depth >= MAX_KEEP_WITH_NEXT_DEPTH {
            return 0.0;
        }
        let Some(blk) = blocks.get(idx) else {
            return 0.0;
        };
        match blk {
            DocumentBlock::Heading {
                level,
                text,
                keep_with_next,
            } => {
                let (fs, sb, sa) = heading_metrics(*level);
                let lh = fs * 1.3;
                let lines = self.wrap(text, PdfFont::SansBold, fs, self.cw).len();
                let own = sb + lines as f32 * lh + sa;
                let tail = if *keep_with_next {
                    self.min_following_height(blocks, idx + 1, depth + 1)
                } else {
                    0.0
                };
                (own + tail).min(self.ch)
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
                let lines = self.wrap(text, *font, fs, self.cw).len();
                let o = self.spec.orphans.max(1) as usize;
                let w = self.spec.widows.max(1) as usize;
                // A paragraph with fewer than `orphans + widows` lines cannot split cleanly,
                // so `keep_with_next` reserves the full paragraph height.
                let min_lines = if lines < o + w { lines } else { o };
                (lh * min_lines as f32).min(self.ch)
            }
            DocumentBlock::Rule { thickness, .. } => finite_pos(*thickness, 0.75) + 4.0,
            DocumentBlock::Table {
                headers,
                rows,
                col_weights,
                ..
            } => min_table_start_height(self.cw, self.ch, headers, rows, col_weights, self.fonts),
            DocumentBlock::Callout { title, body, .. } => {
                self.measure_callout_height(title, body).min(self.ch)
            }
            DocumentBlock::Image {
                image,
                width_pt,
                height_pt,
                ..
            } => image
                .dimensions()
                .map(|dims| {
                    self.fit_image_size(dims, *width_pt, *height_pt)
                        .1
                        .min(self.ch)
                })
                .unwrap_or(0.0),
            DocumentBlock::PageBreak => 0.0,
        }
    }

    fn fit_image_size(
        &self,
        nat_dims: (u32, u32),
        width_pt: Option<f32>,
        height_pt: Option<f32>,
    ) -> (f32, f32) {
        let (nat_w, nat_h) = (nat_dims.0 as f32, nat_dims.1 as f32);
        let aspect = (nat_w / nat_h.max(1.0)).clamp(0.05, 20.0);
        let (mut w, mut h) = match (width_pt, height_pt) {
            (Some(wp), Some(hp)) => (finite_pos(wp, nat_w), finite_pos(hp, nat_h)),
            (Some(wp), None) => {
                let fw = finite_pos(wp, nat_w);
                (fw, fw / aspect)
            }
            (None, Some(hp)) => {
                let fh = finite_pos(hp, nat_h);
                (fh * aspect, fh)
            }
            (None, None) => {
                let fw = nat_w.min(self.cw);
                (fw, fw / aspect)
            }
        };
        if w > self.cw {
            let scale = self.cw / w.max(1.0);
            w = self.cw;
            h *= scale;
        }
        if h > self.ch {
            let scale = self.ch / h.max(1.0);
            h = self.ch;
            w *= scale;
        }
        (w.max(1.0), h.max(1.0))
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
        let lines = self.wrap(text, font, fs, self.cw);
        let orphans = self.spec.orphans.max(1) as usize;
        let widows = self.spec.widows.max(1) as usize;

        let mut start = 0usize;
        while start < lines.len() {
            let rem_lines = lines.len() - start;
            let avail = ((self.remaining() + 1e-3) / lh).floor().max(0.0) as usize;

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

    fn emit_callout_box(&mut self, top: f32, height: f32, accent: ColorRgba, bg: ColorRgba) {
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: self.cw,
            height,
            fill: Some(bg),
            stroke: Some((TABLE_BORDER_COLOR, 0.5)),
        });
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: 3.5,
            height,
            fill: Some(accent),
            stroke: None,
        });
    }

    fn layout_callout(&mut self, title: &str, body: &str, accent: ColorRgba, bg: ColorRgba) {
        let inner_w = (self.cw - CALLOUT_PAD * 2.0 - 4.0).max(24.0);
        let title_lines = self.wrap(title, PdfFont::SansBold, 10.5, inner_w);
        let body_lines = self.wrap(body, PdfFont::Sans, 9.5, inner_w);
        let box_h = CALLOUT_PAD * 2.0
            + title_lines.len() as f32 * CALLOUT_TITLE_LH
            + 3.0
            + body_lines.len() as f32 * CALLOUT_BODY_LH;

        if box_h <= self.ch + 1e-3 {
            if self.page_has_content() && self.remaining() < box_h {
                self.new_page();
            }
            let top = self.cursor_y;
            self.emit_callout_box(top, box_h, accent, bg);
            let mut y = top + CALLOUT_PAD;
            for line in title_lines {
                self.push_prim(PagePrimitive::Text {
                    x: self.cx + CALLOUT_PAD + 4.0,
                    y,
                    width: inner_w,
                    font: PdfFont::SansBold,
                    font_size: 10.5,
                    color: HEADING_COLOR,
                    align: PageTextAlign::Left,
                    text: line,
                });
                y += CALLOUT_TITLE_LH;
            }
            y += 3.0;
            for line in body_lines {
                self.push_prim(PagePrimitive::Text {
                    x: self.cx + CALLOUT_PAD + 4.0,
                    y,
                    width: inner_w,
                    font: PdfFont::Sans,
                    font_size: 9.5,
                    color: HEADING_COLOR,
                    align: PageTextAlign::Left,
                    text: line,
                });
                y += CALLOUT_BODY_LH;
            }
            self.cursor_y = top + box_h + 10.0;
            return;
        }

        // Oversized callout (`box_h > self.ch`): split cleanly line-by-line across pages with
        // per-page background and left accent stripe so it never overflows into the footer.
        let mut items: Vec<(PdfFont, f32, f32, String)> =
            Vec::with_capacity(title_lines.len() + body_lines.len());
        for line in title_lines {
            items.push((PdfFont::SansBold, 10.5, CALLOUT_TITLE_LH, line));
        }
        for line in body_lines {
            items.push((PdfFont::Sans, 9.5, CALLOUT_BODY_LH, line));
        }
        let mut cursor = 0usize;
        while cursor < items.len() {
            let first_h = CALLOUT_PAD * 2.0 + items[cursor].2;
            if self.page_has_content() && self.remaining() < first_h {
                self.new_page();
            }
            let avail_inner = (self.remaining() - CALLOUT_PAD * 2.0).max(items[cursor].2);
            let mut slice_inner = 0.0_f32;
            let mut end = cursor;
            while end < items.len()
                && (end == cursor || slice_inner + items[end].2 <= avail_inner + 1e-3)
            {
                slice_inner += items[end].2;
                end += 1;
            }
            let slice_h = CALLOUT_PAD * 2.0 + slice_inner;
            let top = self.cursor_y;
            self.emit_callout_box(top, slice_h, accent, bg);
            let mut y = top + CALLOUT_PAD;
            for (font, fs, lh, text) in &items[cursor..end] {
                self.push_prim(PagePrimitive::Text {
                    x: self.cx + CALLOUT_PAD + 4.0,
                    y,
                    width: inner_w,
                    font: *font,
                    font_size: *fs,
                    color: HEADING_COLOR,
                    align: PageTextAlign::Left,
                    text: text.clone(),
                });
                y += *lh;
            }
            self.cursor_y = top + slice_h;
            cursor = end;
            if cursor < items.len() {
                self.new_page();
            } else {
                self.cursor_y += 10.0;
            }
        }
    }

    fn apply_running_chrome(&mut self, header: Option<&str>, footer: Option<&str>) {
        let total = self.pages.len();
        let mt = finite_non_neg(self.spec.margins.top, 54.0).min(self.ph * 0.35);
        let mb = finite_non_neg(self.spec.margins.bottom, 54.0).min(self.ph * 0.35);
        let fh = finite_non_neg(self.spec.footer_height_pt, 0.0).min(self.ph * 0.15);
        let max_y = (self.ph - 10.0).max(0.0);
        let header_y = (mt * 0.55).min((self.cy - 10.0).max(2.0)).clamp(2.0, max_y);
        let footer_y = (self.ph - mb - fh * 0.45)
            .max(self.cy + self.ch + 2.0)
            .clamp(0.0, max_y);

        for page in &mut self.pages {
            let page_num = (page.index + 1).to_string();
            let total_str = total.to_string();
            if let Some(tpl) = header {
                let text = tpl
                    .replace("{page}", &page_num)
                    .replace("{total}", &total_str);
                page.primitives.push(PagePrimitive::Text {
                    x: self.cx,
                    y: header_y,
                    width: self.cw,
                    font: PdfFont::Sans,
                    font_size: 8.5,
                    color: MUTED_COLOR,
                    align: PageTextAlign::Right,
                    text,
                });
            }
            if let Some(tpl) = footer {
                let text = tpl
                    .replace("{page}", &page_num)
                    .replace("{total}", &total_str);
                page.primitives.push(PagePrimitive::Text {
                    x: self.cx,
                    y: footer_y,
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
/// widow/orphan rules, chained `keep_with_next` headings, repeating multi-page table headers,
/// splittable tall callouts/rows, and running `{page}`/`{total}` headers & footers.
pub fn paginate_document(spec: &DocumentSpec) -> PaginatedDocument {
    paginate_document_with_fonts(spec, &PdfFontSet::default())
}

/// Paginates `spec` using real embedded TrueType glyph advance widths from `fonts` when
/// configured, falling back to CJK/emoji-aware metrics otherwise.
pub fn paginate_document_with_fonts(spec: &DocumentSpec, fonts: &PdfFontSet) -> PaginatedDocument {
    let mut p = Paginator::new(spec.page, fonts);

    for (idx, block) in spec.blocks.iter().enumerate() {
        match block {
            DocumentBlock::Heading {
                level,
                text,
                keep_with_next,
            } => {
                let (fs, sb, sa) = heading_metrics(*level);
                let lh = fs * 1.3;
                let lines = p.wrap(text, PdfFont::SansBold, fs, p.cw);
                let heading_h = lines.len() as f32 * lh + sa;
                let extra_before = if p.page_has_content() { sb } else { 0.0 };
                let lookahead = if *keep_with_next {
                    p.min_following_height(&spec.blocks, idx + 1, 0)
                } else {
                    0.0
                };
                if p.page_has_content()
                    && p.remaining() + 1e-3 < extra_before + heading_h + lookahead
                {
                    p.new_page();
                } else {
                    p.cursor_y += extra_before;
                }
                for line in lines {
                    if p.page_has_content() && p.remaining() + 1e-3 < lh {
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
            DocumentBlock::Image {
                image,
                width_pt,
                height_pt,
                align,
                space_after,
            } => {
                if let Some(dims) = image.dimensions() {
                    let (w, h) = p.fit_image_size(dims, *width_pt, *height_pt);
                    let sa = finite_non_neg(*space_after, 10.0);
                    if p.page_has_content() && p.remaining() + 1e-3 < h {
                        p.new_page();
                    }
                    let x = match align {
                        PageTextAlign::Left => p.cx,
                        PageTextAlign::Center => p.cx + ((p.cw - w) * 0.5).max(0.0),
                        PageTextAlign::Right => p.cx + (p.cw - w).max(0.0),
                    };
                    p.push_prim(PagePrimitive::Image {
                        x,
                        y: p.cursor_y,
                        width: w,
                        height: h,
                        image: image.clone(),
                    });
                    p.cursor_y += h + sa;
                }
            }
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
