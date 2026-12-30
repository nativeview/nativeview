//! Deterministic document pagination engine ([`paginate_document`]) with widow/orphan line
//! control, chained `keep_with_next` headings, repeating multi-page table headers, splittable
//! oversized callouts, and 2-pass `{page}`/`{total}` running headers & footers.

use nativeview_abi::ColorRgba;

use crate::Theme;

use super::pdf::{Faces, PdfFontSet, PdfImage};
use super::table::min_table_start_height;
use super::types::{
    DocumentBlock, DocumentSpec, MAX_FONT_PT, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage, PdfFont, finite_non_neg, finite_pos,
};
use super::wrap::wrap_lines;

pub(crate) const HEADING_COLOR: ColorRgba = Theme::LIGHT.text.primary;
pub(crate) const MUTED_COLOR: ColorRgba = Theme::LIGHT.text.secondary;
pub(crate) const TABLE_HEADER_BG: ColorRgba = Theme::LIGHT.surface.subtle;
pub(crate) const TABLE_BORDER_COLOR: ColorRgba = Theme::LIGHT.border.strong;

const MAX_KEEP_WITH_NEXT_DEPTH: u8 = 8;
/// An image shrinks to no less than this to stay below the heading that opens its page.
const MIN_KEPT_IMAGE_SCALE: f32 = 0.5;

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
    pub(crate) faces: Faces<'a>,
    pub(crate) pw: f32,
    pub(crate) ph: f32,
    pub(crate) cx: f32,
    pub(crate) cy: f32,
    pub(crate) cw: f32,
    pub(crate) ch: f32,
    pub(crate) pages: Vec<PaginatedPage>,
    pub(crate) cursor_y: f32,
    /// The page holds nothing but headings that are kept with the next block. A block that moved to
    /// a new page would strand them, so it makes do with the room they leave.
    pub(crate) heads_page: bool,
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
            faces: fonts.faces(),
            pw,
            ph,
            cx,
            cy,
            cw,
            ch,
            pages: vec![first],
            cursor_y: cy,
            heads_page: false,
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
        wrap_lines(text, font, font_size, max_w, self.faces.get(font).as_ref())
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
    pub(crate) fn fits(&self, height: f32) -> bool {
        height <= self.remaining() + 1e-3
    }

    #[inline]
    pub(crate) fn page_has_content(&self) -> bool {
        self.pages.last().is_some_and(|p| !p.primitives.is_empty())
    }

    /// Whether the next block gains room on a new page and leaves no heading behind.
    #[inline]
    pub(crate) fn may_move(&self) -> bool {
        self.page_has_content() && !self.heads_page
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
        self.heads_page = false;
    }

    #[inline]
    pub(crate) fn push_prim(&mut self, prim: PagePrimitive) {
        self.heads_page = false;
        if let Some(page) = self.pages.last_mut() {
            page.primitives.push(prim);
        }
    }

    fn paragraph_metrics(&self, size: f32, spacing: f32) -> (f32, f32) {
        let fs = finite_pos(size, 10.5).min(MAX_FONT_PT).min(self.ch);
        let lh = (fs * finite_pos(spacing, 1.45).max(1.0)).min(self.ch);
        (fs, lh)
    }

    /// Puts `lines` below each other, `line_height` apart.
    fn push_lines(
        &mut self,
        lines: &[String],
        font: PdfFont,
        font_size: f32,
        line_height: f32,
        color: ColorRgba,
    ) {
        for line in lines {
            self.push_prim(PagePrimitive::Text {
                x: self.cx,
                y: self.cursor_y,
                width: self.cw,
                font,
                font_size,
                color,
                align: PageTextAlign::Left,
                text: line.clone(),
            });
            self.cursor_y += line_height;
        }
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
                let (fs, lh) = self.paragraph_metrics(*font_size, *line_height);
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
            } => min_table_start_height(self.cw, self.ch, headers, rows, col_weights, &self.faces),
            DocumentBlock::Callout { title, body, .. } => {
                self.measure_callout_height(title, body).min(self.ch)
            }
            DocumentBlock::Image {
                image,
                width_pt,
                height_pt,
                ..
            } => match image.dimensions() {
                Some(dims) => self.fit_image_size(dims, *width_pt, *height_pt).1,
                // It is left out, so the heading belongs to what comes after it.
                None => self.min_following_height(blocks, idx + 1, depth + 1),
            },
            DocumentBlock::PageBreak => 0.0,
        }
    }

    fn fit_image_size(
        &self,
        nat_dims: (u32, u32),
        width_pt: Option<f32>,
        height_pt: Option<f32>,
    ) -> (f32, f32) {
        // A valid image always has positive dimensions. Use f64 for the intermediate
        // ratio so even a requested f32::MAX extent can be fitted without overflowing.
        let (nw, nh) = (f64::from(nat_dims.0), f64::from(nat_dims.1));
        let axis = |value: Option<f32>| value.filter(|v| v.is_finite() && *v > 0.).map(f64::from);
        let (w, h) = match (axis(width_pt), axis(height_pt)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * nh / nw),
            (None, Some(h)) => (h * nw / nh, h),
            (None, None) => (nw, nh),
        };
        let scale = (f64::from(self.cw) / w).min(f64::from(self.ch) / h).min(1.);
        ((w * scale) as f32, (h * scale) as f32)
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
        let (fs, lh) = self.paragraph_metrics(font_size, line_height);
        let sa = finite_non_neg(space_after, 8.0);
        let lines = self.wrap(text, font, fs, self.cw);
        let orphans = self.spec.orphans.max(1) as usize;
        let widows = self.spec.widows.max(1) as usize;

        let mut rest = lines.as_slice();
        while !rest.is_empty() {
            let avail = ((self.remaining() + 1e-3) / lh).floor().max(0.0) as usize;
            let mut take = rest.len().min(avail.max(1));
            // Split, or push to the next page, honoring orphan & widow counts.
            if rest.len() > avail {
                let may_move = self.may_move() || (avail == 0 && self.page_has_content());
                if avail < orphans && may_move {
                    self.new_page();
                    continue;
                }
                let left_after = rest.len() - take;
                if left_after > 0 && left_after < widows {
                    let pull = widows - left_after;
                    if take > pull && (take - pull) >= orphans {
                        take -= pull;
                    } else if may_move {
                        self.new_page();
                        continue;
                    }
                }
            }
            let (lines, tail) = rest.split_at(take);
            self.push_lines(lines, font, fs, lh, color);
            rest = tail;
            if !rest.is_empty() {
                self.new_page();
            }
        }
        self.cursor_y += sa;
    }

    /// `lookahead` is the room the next block needs at least, if the heading is kept with it.
    fn layout_heading(&mut self, level: u8, text: &str, lookahead: Option<f32>) {
        let (fs, space_before, space_after) = heading_metrics(level);
        let lh = fs * 1.3;
        let lines = self.wrap(text, PdfFont::SansBold, fs, self.cw);
        let before = if self.page_has_content() {
            space_before
        } else {
            0.0
        };
        let height = before + lines.len() as f32 * lh + space_after + lookahead.unwrap_or(0.0);
        if self.may_move() && !self.fits(height) {
            self.new_page();
        } else {
            self.cursor_y += before;
        }
        let mut heads_page = !self.may_move();
        for line in lines {
            if self.page_has_content() && !self.fits(lh) {
                self.new_page();
                heads_page = true;
            }
            self.push_lines(&[line], PdfFont::SansBold, fs, lh, HEADING_COLOR);
        }
        self.cursor_y += space_after;
        self.heads_page = heads_page && lookahead.is_some();
    }

    fn layout_image(
        &mut self,
        image: &PdfImage,
        width_pt: Option<f32>,
        height_pt: Option<f32>,
        align: PageTextAlign,
        space_after: f32,
    ) {
        let Some(dims) = image.dimensions() else {
            return;
        };
        let (mut width, mut height) = self.fit_image_size(dims, width_pt, height_pt);
        if !self.fits(height) {
            let scale = self.remaining() / height;
            if self.heads_page && scale >= MIN_KEPT_IMAGE_SCALE {
                (width, height) = (width * scale, height * scale);
            } else if self.page_has_content() {
                self.new_page();
            }
        }
        let slack = (self.cw - width).max(0.0);
        self.push_prim(PagePrimitive::Image {
            x: self.cx
                + match align {
                    PageTextAlign::Left => 0.0,
                    PageTextAlign::Center => slack * 0.5,
                    PageTextAlign::Right => slack,
                },
            y: self.cursor_y,
            width,
            height,
            image: image.clone(),
        });
        self.cursor_y += height + finite_non_neg(space_after, 10.0);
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
                let lookahead =
                    keep_with_next.then(|| p.min_following_height(&spec.blocks, idx + 1, 0));
                p.layout_heading(*level, text, lookahead);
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
                let th = finite_pos(*thickness, 0.75).min(p.ch);
                let sa = finite_non_neg(*space_after, 10.0);
                if p.page_has_content() && !p.fits(th + 4.0) {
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
            } => p.layout_image(image, *width_pt, *height_pt, *align, *space_after),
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
