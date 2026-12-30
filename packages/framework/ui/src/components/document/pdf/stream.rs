//! Page content stream emission for vector primitives, Standard 14 or embedded Unicode
//! `Identity-H` text runs, `/ExtGState` alpha transparency, and `/XObject` image draws.

use std::fmt::Write as _;

use super::super::types::{
    MAX_FONT_PT, MAX_PAGE_PT, PagePrimitive, PageTextAlign, PaginatedPage, PdfFont, finite_non_neg,
    page_size,
};
use super::super::wrap::estimate_text_width;
use super::encode::{
    MIN_OPERAND, clamp_pdf, clamp_pdf_pos, encode_hex_u16, encode_pdf_string, rgb_triplet,
};
use super::image::PdfImageRegistry;
use super::subset::EmbeddedFontSubset;

pub(crate) struct ResolvedSubsets {
    pub(crate) sans: Option<EmbeddedFontSubset>,
    pub(crate) sans_bold: Option<EmbeddedFontSubset>,
    pub(crate) mono: Option<EmbeddedFontSubset>,
}

impl ResolvedSubsets {
    pub(crate) fn for_font(&self, font: PdfFont) -> Option<&EmbeddedFontSubset> {
        match font {
            PdfFont::Sans => self.sans.as_ref(),
            PdfFont::SansBold => self.sans_bold.as_ref(),
            PdfFont::Mono => self.mono.as_ref(),
        }
    }
}

pub(crate) struct PageStream {
    pub(crate) bytes: Vec<u8>,
    pub(crate) alphas: Vec<u8>,
    pub(crate) image_ids: Vec<usize>,
}

fn ensure_alpha(
    alpha: u8,
    current_alpha: &mut u8,
    alphas: &mut Vec<u8>,
    stream: &mut Vec<u8>,
    tmp: &mut String,
) {
    if alpha == *current_alpha {
        return;
    }
    if !alphas.contains(&alpha) {
        alphas.push(alpha);
    }
    if !alphas.contains(&255) {
        alphas.push(255);
    }
    tmp.clear();
    let _ = writeln!(tmp, "/GS{alpha} gs");
    stream.extend_from_slice(tmp.as_bytes());
    *current_alpha = alpha;
}

fn extent(width: f32, height: f32) -> Option<(f32, f32)> {
    let (w, h) = (clamp_pdf(width), clamp_pdf(height));
    (w > 0. && h > 0.).then_some((w.max(MIN_OPERAND), h.max(MIN_OPERAND)))
}

pub(crate) fn build_page_stream(
    page: &PaginatedPage,
    subsets: &ResolvedSubsets,
    images: &mut PdfImageRegistry,
) -> PageStream {
    let mut s: Vec<u8> = Vec::with_capacity(page.primitives.len() * 48);
    let mut tmp = String::with_capacity(128);
    let mut alphas: Vec<u8> = Vec::new();
    let mut image_ids: Vec<usize> = Vec::new();
    let mut current_alpha = 255u8;
    let (_, ph) = page_size(page.width_pt, page.height_pt);

    for prim in &page.primitives {
        match prim {
            PagePrimitive::Rect {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => {
                let rx = clamp_pdf(*x);
                let Some((rw, rh)) = extent(*width, *height) else {
                    continue;
                };
                let ry = clamp_pdf(ph - clamp_pdf(*y) - rh);
                if let Some(fc) = fill
                    && fc.a > 0
                {
                    ensure_alpha(fc.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                    let (r, g, b) = rgb_triplet(*fc);
                    tmp.clear();
                    let _ = writeln!(
                        tmp,
                        "{r:.4} {g:.4} {b:.4} rg {rx:.2} {ry:.2} {rw:.2} {rh:.2} re f"
                    );
                    s.extend_from_slice(tmp.as_bytes());
                }
                if let Some((sc, sw)) = stroke
                    && sc.a > 0
                    && sw.is_finite()
                    && *sw > 0.
                {
                    ensure_alpha(sc.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                    let (r, g, b) = rgb_triplet(*sc);
                    let w = clamp_pdf_pos(*sw, 0.5, MAX_PAGE_PT);
                    tmp.clear();
                    let _ = writeln!(
                        tmp,
                        "{w:.2} w {r:.4} {g:.4} {b:.4} RG {rx:.2} {ry:.2} {rw:.2} {rh:.2} re S"
                    );
                    s.extend_from_slice(tmp.as_bytes());
                }
            }
            PagePrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => {
                if color.a == 0 {
                    continue;
                }
                ensure_alpha(color.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                let (r, g, b) = rgb_triplet(*color);
                let w = clamp_pdf_pos(*thickness, 0.5, MAX_PAGE_PT);
                let px1 = clamp_pdf(*x1);
                let py1 = clamp_pdf(ph - clamp_pdf(*y1));
                let px2 = clamp_pdf(*x2);
                let py2 = clamp_pdf(ph - clamp_pdf(*y2));
                tmp.clear();
                let _ = writeln!(
                    tmp,
                    "{w:.2} w {r:.4} {g:.4} {b:.4} RG {px1:.2} {py1:.2} m {px2:.2} {py2:.2} l S"
                );
                s.extend_from_slice(tmp.as_bytes());
            }
            PagePrimitive::Text {
                x,
                y,
                width,
                font,
                font_size,
                color,
                align,
                text,
            } => {
                if text.is_empty() || color.a == 0 {
                    continue;
                }
                ensure_alpha(color.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                let fs = clamp_pdf_pos(*font_size, 10.5, MAX_FONT_PT);
                let box_w = clamp_pdf(finite_non_neg(*width, 0.0));
                let subset = subsets.for_font(*font);
                let text_w = clamp_pdf(match subset {
                    Some(sub) => sub.measure_text_width(text, fs),
                    None => estimate_text_width(text, *font, fs),
                });
                let base_x = clamp_pdf(*x);
                let px = clamp_pdf(match align {
                    PageTextAlign::Left => base_x,
                    PageTextAlign::Center => base_x + ((box_w - text_w) * 0.5).max(0.0),
                    PageTextAlign::Right => base_x + (box_w - text_w).max(0.0),
                });
                let py = clamp_pdf(ph - clamp_pdf(*y) - fs * 0.8);
                let (r, g, b) = rgb_triplet(*color);
                tmp.clear();
                let _ = write!(
                    tmp,
                    "BT {} {fs:.2} Tf {r:.4} {g:.4} {b:.4} rg 1 0 0 1 {px:.2} {py:.2} Tm ",
                    font.pdf_resource_name()
                );
                s.extend_from_slice(tmp.as_bytes());
                if let Some(sub) = subset {
                    let cids = sub.encode_text_cids(text);
                    encode_hex_u16(&cids, &mut s);
                } else {
                    encode_pdf_string(text, &mut s);
                }
                s.extend_from_slice(b" Tj ET\n");
            }
            PagePrimitive::Image {
                x,
                y,
                width,
                height,
                image,
            } => {
                let Some((rw, rh)) = extent(*width, *height) else {
                    continue;
                };
                let Some(im_idx) = images.insert(image) else {
                    continue;
                };
                if !image_ids.contains(&im_idx) {
                    image_ids.push(im_idx);
                }
                ensure_alpha(255, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                let rx = clamp_pdf(*x);
                let ry = clamp_pdf(ph - clamp_pdf(*y) - rh);
                tmp.clear();
                let _ = writeln!(
                    tmp,
                    "q {rw:.2} 0 0 {rh:.2} {rx:.2} {ry:.2} cm /Im{im_idx} Do Q"
                );
                s.extend_from_slice(tmp.as_bytes());
            }
        }
    }
    alphas.sort_unstable();
    image_ids.sort_unstable();
    PageStream {
        bytes: s,
        alphas,
        image_ids,
    }
}
