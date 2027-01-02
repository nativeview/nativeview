//! Deterministic, XSS-safe SVG `d="..."` path and standalone `<svg>` text exporters.

use core::fmt::Write as _;

use nativeview_abi::svg_path::SvgPathCmd;
use nativeview_abi::ColorRgba;

use crate::outline::StrokeOutline;
use crate::types::{finite_or, InkDocument, InkRect, StrokeStyle};

/// Options controlling standalone `<svg>` export via [`write_svg_into`] and [`to_svg`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgExportOptions {
    /// Decimal digits for SVG coordinates (`0..=4`, default `2`).
    pub precision: u8,
    /// When `true`, emit `fill="currentColor"` so the SVG inherits text color in light/dark mode.
    pub use_current_color: bool,
    /// When `Some(padding)`, tightly trim the exported `viewBox` around the drawn ink bounds.
    pub trim_padding: Option<f32>,
    /// Optional explicit `viewBox` override `(x, y, width, height)`.
    pub view_box: Option<InkRect>,
}

impl Default for SvgExportOptions {
    #[inline]
    fn default() -> Self {
        Self {
            precision: 2,
            use_current_color: false,
            trim_padding: None,
            view_box: None,
        }
    }
}

/// Writes an SVG number rounded to `precision` decimal places (`0..=4`), stripping trailing zeros
/// and canonicalizing `-0.0` to `0` with zero heap allocations.
fn write_coord(out: &mut String, v: f32, precision: u8) {
    let v = finite_or(v, 0.0);
    let p = precision.min(4);
    let scale = match p {
        0 => 1.0_f64,
        1 => 10.0_f64,
        2 => 100.0_f64,
        3 => 1_000.0_f64,
        _ => 10_000.0_f64,
    };
    let rounded = (f64::from(v) * scale).round();
    if rounded == 0.0 || !rounded.is_finite() {
        out.push('0');
        return;
    }
    let neg = rounded < 0.0;
    let abs = rounded.abs();
    if abs > (i64::MAX as f64) {
        let _ = write!(out, "{v:.2}");
        return;
    }
    let scaled = abs as u64;
    let div = scale as u64;
    let int_part = scaled / div;
    let frac_part = scaled % div;
    if neg {
        out.push('-');
    }
    let _ = write!(out, "{int_part}");
    if frac_part > 0 {
        out.push('.');
        let mut digits = [b'0'; 4];
        let mut rem = frac_part;
        for idx in (0..usize::from(p)).rev() {
            digits[idx] = b'0' + (rem % 10) as u8;
            rem /= 10;
        }
        let mut len = usize::from(p);
        while len > 0 && digits[len - 1] == b'0' {
            len -= 1;
        }
        for &b in &digits[..len] {
            out.push(char::from(b));
        }
    }
}

fn write_hex_color(out: &mut String, c: ColorRgba) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push('#');
    for ch in [c.r, c.g, c.b] {
        out.push(char::from(HEX[usize::from(ch >> 4)]));
        out.push(char::from(HEX[usize::from(ch & 0x0f)]));
    }
}

/// Appends the SVG path `d="..."` data for `outline` into `out` with zero intermediate allocations.
pub fn write_outline_svg_path_d(outline: &StrokeOutline, precision: u8, out: &mut String) {
    let mut first = true;
    outline.emit_path_commands(|cmd| {
        if !first {
            out.push(' ');
        }
        first = false;
        match cmd {
            SvgPathCmd::MoveTo(x, y) => {
                out.push('M');
                write_coord(out, x, precision);
                out.push(' ');
                write_coord(out, y, precision);
            }
            SvgPathCmd::LineTo(x, y) => {
                out.push('L');
                write_coord(out, x, precision);
                out.push(' ');
                write_coord(out, y, precision);
            }
            SvgPathCmd::QuadTo(cx, cy, x, y) => {
                out.push('Q');
                write_coord(out, cx, precision);
                out.push(' ');
                write_coord(out, cy, precision);
                out.push(' ');
                write_coord(out, x, precision);
                out.push(' ');
                write_coord(out, y, precision);
            }
            SvgPathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                out.push('C');
                write_coord(out, x1, precision);
                out.push(' ');
                write_coord(out, y1, precision);
                out.push(' ');
                write_coord(out, x2, precision);
                out.push(' ');
                write_coord(out, y2, precision);
                out.push(' ');
                write_coord(out, x, precision);
                out.push(' ');
                write_coord(out, y, precision);
            }
            SvgPathCmd::Close => out.push('Z'),
        }
    });
}

impl StrokeOutline {
    /// Writes this outline's SVG `d="..."` path string into `out` (reusing `out`'s buffer).
    pub fn write_svg_path_d(&self, precision: u8, out: &mut String) {
        out.clear();
        write_outline_svg_path_d(self, precision, out);
    }

    /// Formats this outline as an SVG `d="..."` path string with 2-decimal precision.
    #[must_use]
    pub fn to_svg_path_d(&self) -> String {
        let mut out = String::with_capacity(self.len().saturating_mul(24).saturating_add(64));
        write_outline_svg_path_d(self, 2, &mut out);
        out
    }
}

/// Writes a standalone `<svg xmlns="http://www.w3.org/2000/svg" viewBox="...">...</svg>`
/// document for `doc` into `out`.
pub fn write_svg_into(doc: &InkDocument, options: &SvgExportOptions, out: &mut String) {
    out.clear();
    let view_box = if let Some(vb) = options.view_box {
        InkRect::new(vb.x, vb.y, vb.width, vb.height)
    } else if let Some(pad) = options.trim_padding {
        doc.bounds().map_or_else(
            || InkRect::new(0.0, 0.0, doc.width.max(1.0), doc.height.max(1.0)),
            |b| b.pad(pad),
        )
    } else if doc.width > 0.0 && doc.height > 0.0 {
        InkRect::new(0.0, 0.0, doc.width, doc.height)
    } else {
        doc.bounds()
            .unwrap_or_else(|| InkRect::new(0.0, 0.0, 1.0, 1.0))
    };

    out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"");
    write_coord(out, view_box.x, options.precision);
    out.push(' ');
    write_coord(out, view_box.y, options.precision);
    out.push(' ');
    write_coord(out, view_box.width.max(1e-3), options.precision);
    out.push(' ');
    write_coord(out, view_box.height.max(1e-3), options.precision);
    out.push_str("\">");

    let mut outline = StrokeOutline::new(StrokeStyle::default());
    for stroke in &doc.strokes {
        stroke.build_outline_into(&mut outline);
        if outline.is_empty() {
            continue;
        }
        out.push_str("<path d=\"");
        write_outline_svg_path_d(&outline, options.precision, out);
        out.push_str("\" fill=\"");
        if options.use_current_color {
            out.push_str("currentColor");
        } else {
            write_hex_color(out, stroke.style.color);
        }
        out.push('"');
        if !options.use_current_color && stroke.style.color.a < 255 {
            out.push_str(" fill-opacity=\"");
            write_coord(out, f32::from(stroke.style.color.a) / 255.0, 3);
            out.push('"');
        }
        out.push_str("/>");
    }
    out.push_str("</svg>");
}

/// Serializes `doc` into a standalone `<svg>` document string.
#[must_use]
pub fn to_svg(doc: &InkDocument, options: &SvgExportOptions) -> String {
    let mut out = String::with_capacity(doc.strokes.len().saturating_mul(128).saturating_add(96));
    write_svg_into(doc, options, &mut out);
    out
}

impl InkDocument {
    /// Writes a standalone `<svg>` document into a caller-reused `String`.
    pub fn write_svg_into(&self, options: &SvgExportOptions, out: &mut String) {
        write_svg_into(self, options, out);
    }

    /// Serializes this document as a standalone `<svg>` text string.
    #[must_use]
    pub fn to_svg(&self, options: &SvgExportOptions) -> String {
        to_svg(self, options)
    }
}
