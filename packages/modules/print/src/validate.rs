//! Shared validation, paper-size geometry, page-range parsing, and CSS `@page` formatting for
//! [`crate::PrintOptions`] across all native and web hosts.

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

/// Validates a comma-separated 1-based page range string such as `""`, `"1-3,5"`, or `"2"`.
///
/// Hosts that do not expose programmatic page-range pre-selection in their OS print dialog still
/// validate `options.page_ranges` through this parser and let the user refine ranges in the OS UI.
pub fn parse_page_ranges(raw: &str) -> Result<Vec<PageRange>, NvModStatus> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let token = part.trim();
        if token.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        if let Some((a, b)) = token.split_once('-') {
            let start: u32 = a.trim().parse().map_err(|_| NvModStatus::InvalidArg)?;
            let end: u32 = b.trim().parse().map_err(|_| NvModStatus::InvalidArg)?;
            if start == 0 || end < start {
                return Err(NvModStatus::InvalidArg);
            }
            out.push(PageRange { start, end });
        } else {
            let page: u32 = token.parse().map_err(|_| NvModStatus::InvalidArg)?;
            if page == 0 {
                return Err(NvModStatus::InvalidArg);
            }
            out.push(PageRange {
                start: page,
                end: page,
            });
        }
    }
    Ok(out)
}

/// Validates [`PageMargins`] ensuring all four insets are finite and non-negative.
pub fn validate_margins(margins: &PageMargins) -> Result<(), NvModStatus> {
    let vals = [
        margins.top_pt,
        margins.right_pt,
        margins.bottom_pt,
        margins.left_pt,
    ];
    if vals
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0 && *v <= MAX_PAGE_PT * 0.45)
    {
        Ok(())
    } else {
        Err(NvModStatus::InvalidArg)
    }
}

/// Validates [`PrintOptions`] before dispatching to a print provider.
pub fn validate_options(options: &PrintOptions) -> Result<(f64, f64), NvModStatus> {
    if options.copies == 0 || options.copies > 999 {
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
    let _ = parse_page_ranges(&options.page_ranges)?;
    Ok(dims)
}

/// Validates raw PDF bytes: non-empty, within [`MAX_PDF_BYTES`], and starting with `%PDF-`.
pub fn validate_pdf_bytes(pdf_bytes: &[u8]) -> Result<(), NvModStatus> {
    if pdf_bytes.len() < 8 || pdf_bytes.len() > MAX_PDF_BYTES || !pdf_bytes.starts_with(b"%PDF-") {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates HTML markup payload: non-empty (not whitespace-only) and within [`MAX_HTML_BYTES`].
pub fn validate_html(html: &str) -> Result<(), NvModStatus> {
    if html.trim().is_empty() || html.len() > MAX_HTML_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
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
        PaperSize::Custom => format!("{w:.2}pt {h:.2}pt"),
    };
    let adjust = if options.print_backgrounds {
        "exact"
    } else {
        "economy"
    };
    let mut css = String::with_capacity(160);
    let _ = write!(
        css,
        "@page {{ size: {size_css}; margin: {:.2}pt {:.2}pt {:.2}pt {:.2}pt; }}\n\
         @media print {{ html, body {{ -webkit-print-color-adjust: {adjust}; print-color-adjust: {adjust}; }} }}",
        options.margins.top_pt,
        options.margins.right_pt,
        options.margins.bottom_pt,
        options.margins.left_pt,
    );
    Ok(css)
}
