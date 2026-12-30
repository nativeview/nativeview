//! Shared validation, paper-size geometry, page-range parsing, and CSS `@page` formatting for
//! [`crate::PrintOptions`] across all native and web hosts.
//!
//! A host is also called straight from its own language, so each one carries these rules
//! (`web/js/host.js`, `Rules.swift`, `Rules.kt`, `rules.hpp`). All of them replay
//! `tests/fixtures/validation.tsv`: a rule that changes here changes there too.

use std::fmt::Write as _;

use nativeview_abi::NvModStatus;

use crate::spec::{Orientation, PageMargins, PaperSize, PrintOptions};

/// Maximum accepted in-memory PDF payload size (64 MiB).
pub const MAX_PDF_BYTES: usize = 64 * 1024 * 1024;
/// Maximum accepted HTML payload size (16 MiB).
pub const MAX_HTML_BYTES: usize = 16 * 1024 * 1024;
/// Maximum supported page dimension in typographic points (ISO 32000 Annex C: 14,400 pt = 200 in).
pub const MAX_PAGE_PT: f64 = 14_400.0;
/// Minimum supported page dimension in typographic points (1 in).
pub const MIN_PAGE_PT: f64 = 72.0;
/// Maximum supported page margin in typographic points (45 % of [`MAX_PAGE_PT`]).
pub const MAX_MARGIN_PT: f64 = 6_480.0;
/// Maximum supported copy count.
pub const MAX_COPIES: u32 = 999;

/// Inclusive 1-based page range (`start <= end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRange {
    pub start: u32,
    pub end: u32,
}

/// Returns `(width_pt, height_pt)` for `paper` and `orientation` in typographic points (`72 pt/in`).
pub fn resolve_paper_dimensions_pt(
    paper: PaperSize,
    custom_width_pt: f64,
    custom_height_pt: f64,
    orientation: Orientation,
) -> Result<(f64, f64), NvModStatus> {
    let (w, h) = match paper {
        PaperSize::A4 => (595.28, 841.89),
        PaperSize::Letter => (612.0, 792.0),
        PaperSize::Legal => (612.0, 1008.0),
        PaperSize::A5 => (419.53, 595.28),
        PaperSize::Custom => {
            if !custom_width_pt.is_finite()
                || !custom_height_pt.is_finite()
                || !(MIN_PAGE_PT..=MAX_PAGE_PT).contains(&custom_width_pt)
                || !(MIN_PAGE_PT..=MAX_PAGE_PT).contains(&custom_height_pt)
            {
                return Err(NvModStatus::InvalidArg);
            }
            (custom_width_pt, custom_height_pt)
        }
    };
    match orientation {
        Orientation::Portrait => Ok((w, h)),
        Orientation::Landscape => Ok((h, w)),
    }
}

fn page_number(value: &str) -> Result<u32, NvModStatus> {
    let digits = value.trim_ascii();
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(NvModStatus::InvalidArg);
    }
    digits
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(NvModStatus::InvalidArg)
}

fn page_ranges(raw: &str) -> impl Iterator<Item = Result<PageRange, NvModStatus>> + '_ {
    let raw = raw.trim_ascii();
    raw.split(',')
        .filter(move |_| !raw.is_empty())
        .map(|token| {
            let (start, end) = if let Some((a, b)) = token.split_once('-') {
                (page_number(a)?, page_number(b)?)
            } else {
                let page = page_number(token)?;
                (page, page)
            };
            (start <= end)
                .then_some(PageRange { start, end })
                .ok_or(NvModStatus::InvalidArg)
        })
}

/// Validates a comma-separated 1-based page range string such as `""`, `"1-3,5"`, or `"2"`.
///
/// Hosts that do not expose programmatic page-range pre-selection in their OS print dialog still
/// validate `options.page_ranges` through this parser and let the user refine ranges in the OS UI.
pub fn parse_page_ranges(raw: &str) -> Result<Vec<PageRange>, NvModStatus> {
    page_ranges(raw).collect()
}

/// Validates [`PageMargins`] ensuring all four insets are finite and within `0..=`[`MAX_MARGIN_PT`].
pub fn validate_margins(margins: &PageMargins) -> Result<(), NvModStatus> {
    let vals = [
        margins.top_pt,
        margins.right_pt,
        margins.bottom_pt,
        margins.left_pt,
    ];
    if vals.iter().all(|v| (0.0..=MAX_MARGIN_PT).contains(v)) {
        Ok(())
    } else {
        Err(NvModStatus::InvalidArg)
    }
}

/// Validates [`PrintOptions`] before dispatching to a print provider.
pub fn validate_options(options: &PrintOptions) -> Result<(f64, f64), NvModStatus> {
    if !(1..=MAX_COPIES).contains(&options.copies) {
        return Err(NvModStatus::InvalidArg);
    }
    validate_margins(&options.margins)?;
    let dims = resolve_paper_dimensions_pt(
        options.paper_size,
        options.custom_width_pt,
        options.custom_height_pt,
        options.orientation,
    )?;
    if options.margins.left_pt + options.margins.right_pt >= dims.0
        || options.margins.top_pt + options.margins.bottom_pt >= dims.1
    {
        return Err(NvModStatus::InvalidArg);
    }
    for range in page_ranges(&options.page_ranges) {
        range?;
    }
    Ok(dims)
}

/// Checks the payload bound and the PDF version, which a line end, a space or a comment ends. The
/// print provider parses the document body.
pub fn validate_pdf_bytes(pdf_bytes: &[u8]) -> Result<(), NvModStatus> {
    if pdf_bytes.len() <= MAX_PDF_BYTES
        && matches!(
            pdf_bytes.strip_prefix(b"%PDF-"),
            Some([
                b'0'..=b'9',
                b'.',
                b'0'..=b'9',
                b'\t' | b'\n' | b'\r' | b' ' | b'%',
                ..
            ])
        )
    {
        Ok(())
    } else {
        Err(NvModStatus::InvalidArg)
    }
}

/// Validates HTML markup payload: more than the whitespace of HTML, and within [`MAX_HTML_BYTES`].
pub fn validate_html(html: &str) -> Result<(), NvModStatus> {
    if html.trim_ascii().is_empty() || html.len() > MAX_HTML_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

// Keep whole points readable without rounding away fractional printable space.
struct Points(f64);

impl std::fmt::Display for Points {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.fract() == 0. {
            write!(f, "{:.2}pt", self.0)
        } else {
            write!(f, "{}pt", self.0)
        }
    }
}

/// Builds a CSS `@page` rule and `print-color-adjust` declaration matching `options`.
pub fn format_css_page_rule(options: &PrintOptions) -> Result<String, NvModStatus> {
    let (w, h) = validate_options(options)?;
    let orient = match options.orientation {
        Orientation::Portrait => "portrait",
        Orientation::Landscape => "landscape",
    };
    let size_css = match options.paper_size {
        PaperSize::A4 => format!("A4 {orient}"),
        PaperSize::Letter => format!("letter {orient}"),
        PaperSize::Legal => format!("legal {orient}"),
        PaperSize::A5 => format!("A5 {orient}"),
        PaperSize::Custom => format!("{} {}", Points(w), Points(h)),
    };
    let adjust = if options.print_backgrounds {
        "exact"
    } else {
        "economy"
    };
    let mut css = String::with_capacity(160);
    let _ = write!(
        css,
        "@page {{ size: {size_css}; margin: {} {} {} {}; }}\n\
         @media print {{ html, body {{ -webkit-print-color-adjust: {adjust}; print-color-adjust: {adjust}; }} }}",
        Points(options.margins.top_pt),
        Points(options.margins.right_pt),
        Points(options.margins.bottom_pt),
        Points(options.margins.left_pt),
    );
    Ok(css)
}
