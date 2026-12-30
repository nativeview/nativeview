//! Compact numeric, color, XML attribute, and geometric path formatting helpers.

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::{
    ContinuousCornerParams, PathVerb, emit_box_shape, emit_continuous_rrect,
};
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;

use super::defs::DefId;

/// Maximum absolute coordinate emitted into path and geometry attributes.
pub(crate) const MAX_COORD_ABS: f32 = 1e6;

#[inline]
pub(crate) const fn fill_rule_str(shape: &BoxShape) -> &'static str {
    match shape.fill_rule() {
        nativeview_tables::ShapeFillRule::NonZero => "nonzero",
        nativeview_tables::ShapeFillRule::EvenOdd => "evenodd",
    }
}

#[inline]
pub(crate) fn open_clip_group(out: &mut String, prefix: &str, id: DefId) {
    out.push_str("<g clip-path=\"");
    id.write_url(prefix, out);
    out.push_str("\">");
}

/// Sanitizes a coordinate to a finite value within `[-MAX_COORD_ABS, MAX_COORD_ABS]`.
#[inline]
pub(crate) fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_COORD_ABS, MAX_COORD_ABS)
    } else {
        0.0
    }
}

pub(crate) use nativeview_abi::finite_non_neg_f32 as safe_radius;

/// Writes `v` rounded to at most 3 fractional digits without trailing zeros or `-0`.
#[inline]
pub(crate) fn write_num(out: &mut String, v: f32) {
    nativeview_abi::num::write_f32(out, sanitize_coord(v));
}

fn write_fixed(out: &mut String, v: f32, places: u8) {
    let mut buffer = [0; 24];
    let value = nativeview_abi::num::format_f64_fixed(&mut buffer, f64::from(v), places);
    out.push_str(value.trim_end_matches('0').trim_end_matches('.'));
}

#[inline]
pub(crate) fn write_alpha(out: &mut String, a: f32) {
    write_fixed(out, nativeview_abi::num::finite_or_f32(a, 1.0).clamp(0.0, 1.0), 4);
}

#[inline]
pub(crate) fn write_font_coord(out: &mut String, v: f32) {
    write_fixed(out, sanitize_coord(v), 1);
}

/// XML 1.0 Char production, including its two excluded BMP noncharacters.
pub(crate) fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

/// Trusted plugin markup can contain user text from the module's own escaping routine.
/// Remove XML-forbidden characters in-place, touching only the appended fragment.
pub(crate) fn write_fragment(out: &mut String, write: impl FnOnce(&mut String)) {
    let start = out.len();
    write(out);
    let Some(first_bad) = out.get(start..).and_then(|t| t.char_indices().find_map(|(i, c)| (!xml_char(c)).then_some(i))) else {
        return;
    };
    // SAFETY: `start` and `first_bad` are UTF-8 char boundaries; we copy complete valid UTF-8
    // characters within `&mut vec[start..]` (`write_pos <= read`) and truncate at `start + write_pos`.
    let vec = unsafe { out.as_mut_vec() };
    let slice = &mut vec[start..];
    let (mut read, mut write_pos) = (first_bad, first_bad);
    while read < slice.len() {
        let b0 = slice[read];
        let len = (if b0 < 0x80 { 1usize } else if b0 < 0xE0 { 2 } else if b0 < 0xF0 { 3 } else { 4 }).min(slice.len() - read);
        if core::str::from_utf8(&slice[read..read + len]).ok().and_then(|s| s.chars().next()).is_some_and(xml_char) {
            if write_pos != read { slice.copy_within(read..read + len, write_pos); }
            write_pos += len;
        }
        read += len;
    }
    vec.truncate(start + write_pos);
}

#[inline]
pub(crate) fn sanitize_rect(r: LayoutRect) -> LayoutRect {
    LayoutRect { x: sanitize_coord(r.x), y: sanitize_coord(r.y), width: sanitize_coord(r.width), height: sanitize_coord(r.height) }
}

pub(crate) fn write_rect_attrs(out: &mut String, r: LayoutRect) {
    write_region(out, sanitize_rect(r));
}

/// Filter bounds already include clamped source coordinates, padding on both sides
/// and a possible rotation. Clamping the extent again can cut off the entire source.
pub(super) fn write_region(out: &mut String, r: LayoutRect) {
    for (name, value) in [(" x",r.x),(" y",r.y),(" width",r.width),(" height",r.height)] {
        out.push_str(name);
        out.push_str("=\"");
        nativeview_abi::num::write_f32(out, value);
        out.push('"');
    }
}

pub(crate) fn viewport_edge(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v.clamp(0.001, MAX_COORD_ABS) } else { 1.0 }
}

/// Writes a small scale factor (e.g. `font_size / units_per_em`) with up to 7 fractional digits,
/// trimming trailing zeros so `units_per_em = 2048` scales stay exact across wide viewports.
#[inline]
pub(crate) fn write_scale(out: &mut String, v: f32) {
    let clean = sanitize_coord(v);
    let scaled = (f64::from(clean) * 10_000_000.0).round() as i64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    let neg = scaled < 0;
    let abs = scaled.unsigned_abs();
    let int_part = abs / 10_000_000;
    let mut frac = (abs % 10_000_000) as u32;
    if neg {
        out.push('-');
    }
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        out.push('.');
        let mut digits = [0u8; 7];
        for d in digits.iter_mut().rev() {
            *d = b'0' + (frac % 10) as u8;
            frac /= 10;
        }
        let mut len = 7usize;
        while len > 1 && digits[len - 1] == b'0' {
            len -= 1;
        }
        for &b in &digits[..len] {
            out.push(b as char);
        }
    }
}

pub(crate) use nativeview_abi::write_hex_rgb;

/// Writes ` fill="#rrggbb"` and optional ` fill-opacity="..."` when `color.a < 255`.
#[inline]
pub(crate) fn write_fill_attrs(out: &mut String, color: ColorRgba) {
    out.push_str(" fill=\"");
    write_hex_rgb(out, color);
    out.push('"');
    if color.a < 255 {
        out.push_str(" fill-opacity=\"");
        write_alpha(out, f32::from(color.a) / 255.0);
        out.push('"');
    }
}

/// Writes ` stroke="#rrggbb"` and optional ` stroke-opacity="..."` when `color.a < 255`.
#[inline]
pub(crate) fn write_stroke_attrs(out: &mut String, color: ColorRgba) {
    out.push_str(" stroke=\"");
    write_hex_rgb(out, color);
    out.push('"');
    if color.a < 255 {
        out.push_str(" stroke-opacity=\"");
        write_alpha(out, f32::from(color.a) / 255.0);
        out.push('"');
    }
}

/// Formats one [`PathVerb`] into an SVG `d="..."` buffer.
#[inline]
pub(crate) fn write_path_verb(out: &mut String, verb: PathVerb, first: &mut bool) {
    if !*first {
        out.push(' ');
    }
    *first = false;
    match verb {
        PathVerb::MoveTo(x, y) => {
            out.push('M');
            write_num(out, x);
            out.push(' ');
            write_num(out, y);
        }
        PathVerb::LineTo(x, y) => {
            out.push('L');
            write_num(out, x);
            out.push(' ');
            write_num(out, y);
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            out.push('C');
            for (i, v) in [c1x, c1y, c2x, c2y, x, y].into_iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                write_num(out, v);
            }
        }
        PathVerb::Close => out.push('Z'),
    }
}

/// Appends a closed axis-aligned rectangle subpath (`M l t H r V b H l Z`) to `out`.
#[inline]
pub(crate) fn write_rect_subpath(out: &mut String, l: f32, t: f32, r: f32, b: f32, first: &mut bool) {
    if !*first {
        out.push(' ');
    }
    *first = false;
    out.push('M');
    write_num(out, l);
    out.push(' ');
    write_num(out, t);
    out.push('H');
    write_num(out, r);
    out.push('V');
    write_num(out, b);
    out.push('H');
    write_num(out, l);
    out.push('Z');
}

/// Appends a closed asymmetric rounded-rectangle subpath with per-corner lead-ins `(px, py)`
/// scaled from `c` (`ContinuousCornerParams` circular or G2 continuous).
pub(crate) fn write_asymmetric_rrect_subpath(
    out: &mut String,
    rect: LayoutRect,
    c: ContinuousCornerParams,
    px: [f32; 4],
    py: [f32; 4],
    first: &mut bool,
) {
    let (l, t, ri, b, inv_p) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height, 1.0 / c.p);
    let corner = |out: &mut String, first: &mut bool, rx: f32, ry: f32, map: &dyn Fn(f32, f32) -> (f32, f32)| {
        if rx <= 0.01 || ry <= 0.01 { return; }
        let segs: &[[(f32, f32); 3]] = if c.is_circular {
            &[[c.c2a, c.c2b, c.p2]]
        } else {
            &[[(c.c1a_x, 0.0), (c.c1b_x, 0.0), c.p1], [c.c2a, c.c2b, c.p2], [(0.0, c.c1b_x), (0.0, c.c1a_x), (0.0, c.p)]]
        };
        for &[(u1, v1), (u2, v2), (ue, ve)] in segs {
            let ((c1x, c1y), (c2x, c2y), (x, y)) = (map(u1, v1), map(u2, v2), map(ue, ve));
            write_path_verb(out, PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y }, first);
        }
    };
    write_path_verb(out, PathVerb::MoveTo(l + px[0], t), first);
    write_path_verb(out, PathVerb::LineTo(ri - px[1], t), first);
    corner(out, first, px[1], py[1], &|u, v| (ri - u * px[1] * inv_p, t + v * py[1] * inv_p));
    write_path_verb(out, PathVerb::LineTo(ri, b - py[2]), first);
    corner(out, first, px[2], py[2], &|u, v| (ri - v * px[2] * inv_p, b - u * py[2] * inv_p));
    write_path_verb(out, PathVerb::LineTo(l + px[3], b), first);
    corner(out, first, px[3], py[3], &|u, v| (l + u * px[3] * inv_p, b - v * py[3] * inv_p));
    write_path_verb(out, PathVerb::LineTo(l, t + py[0]), first);
    corner(out, first, px[0], py[0], &|u, v| (l + v * px[0] * inv_p, t + u * py[0] * inv_p));
    write_path_verb(out, PathVerb::Close, first);
}

/// Appends a closed circular or G2 continuous (squircle) rounded-rectangle subpath to `out`.
pub(crate) fn write_rrect_subpath(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
    first: &mut bool,
) {
    if !rect.is_finite_non_empty() { return; }
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    if r <= 0.01 {
        write_rect_subpath(out, rect.x, rect.y, rect.x + rect.width, rect.y + rect.height, first);
        return;
    }
    if curve == CornerCurve::Continuous {
        emit_continuous_rrect(rect.x, rect.y, rect.width, rect.height, r, |verb| {
            write_path_verb(out, verb, first);
        });
    } else if let Some(c) = ContinuousCornerParams::compute_smoothed(rect.width, rect.height, r, 0.0) {
        write_asymmetric_rrect_subpath(out, rect, c, [c.p; 4], [c.p; 4], first);
    }
}

/// Appends a [`BoxShape`] contour via the single-source `nativeview_engine::shape::emit_box_shape`
/// geometry kernel, returning `true` when at least one path verb was emitted.
pub(crate) fn write_box_shape_subpath(
    out: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    inset_px: f32,
    first: &mut bool,
) -> bool {
    if !rect.is_finite_non_empty() || !inset_px.is_finite() || shape.is_none() {
        return false;
    }
    let start_len = out.len();
    emit_box_shape(shape, rect.x, rect.y, rect.width, rect.height, inset_px, |verb| {
        write_path_verb(out, verb, first);
    });
    out.len() > start_len
}

/// Computes the sanitized axis-aligned bounding box of a [`BoxShape`] contour (using cubic
/// Bézier control-point hulls), returning `None` when no verbs are emitted.
pub(crate) fn box_shape_bounds(
    rect: LayoutRect,
    shape: &BoxShape,
    inset_px: f32,
) -> Option<LayoutRect> {
    if !rect.is_finite_non_empty() || !inset_px.is_finite() || shape.is_none() {
        return None;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) =
        (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut push = |x: f32, y: f32| {
        let (x, y) = (sanitize_coord(x), sanitize_coord(y));
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    emit_box_shape(shape, rect.x, rect.y, rect.width, rect.height, inset_px, |verb| match verb {
        PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => push(x, y),
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            push(c1x, c1y);
            push(c2x, c2y);
            push(x, y);
        }
        PathVerb::Close => {}
    });
    min_x.is_finite().then_some(LayoutRect {
        x: min_x,
        y: min_y,
        width: (max_x - min_x).max(0.0),
        height: (max_y - min_y).max(0.0),
    })
}

/// Writes `<rect ...` or `<path d="..."` opening for a rounded rect (caller finishes with attrs
/// and `/>`). Uses `<rect>` for circular corners and `<path>` for G2 continuous squircles.
pub(crate) fn write_rrect_element_open(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
) {
    let r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    if curve == CornerCurve::Continuous && r > 0.01 {
        out.push_str("<path d=\"");
        let mut first = true;
        write_rrect_subpath(out, rect, r, CornerCurve::Continuous, &mut first);
        out.push('"');
    } else {
        out.push_str("<rect");
        write_rect_attrs(out, rect);
        if r > 0.01 {
            out.push_str(" rx=\"");
            write_num(out, r);
            out.push('"');
        }
    }
}

/// Writes a 2D affine transform attribute (`transform="..."`) when non-identity.
pub(crate) fn write_transform_attr(out: &mut String, m: [f32; 6]) {
    if !m.iter().all(|v| v.is_finite()) {
        return;
    }
    let [a, b, c, d, tx, ty] = m;
    let is_translate = [a, b, c, d] == [1., 0., 0., 1.];
    if is_translate && tx.abs() < 5e-4 && ty.abs() < 5e-4 {
        return;
    }
    if is_translate {
        out.push_str(" transform=\"translate(");
        write_num(out, tx);
        out.push(' ');
        write_num(out, ty);
        out.push_str(")\"");
    } else {
        out.push_str(" transform=\"matrix(");
        write_scale(out, a);
        out.push(' ');
        write_scale(out, b);
        out.push(' ');
        write_scale(out, c);
        out.push(' ');
        write_scale(out, d);
        out.push(' ');
        write_num(out, tx);
        out.push(' ');
        write_num(out, ty);
        out.push_str(")\"");
    }
}

/// Assembles the standalone `<svg ...><style>...</style><defs>...</defs><rect .../>...</svg>`
/// envelope from staged `defs` and `body` buffers into `out`.
pub(crate) fn write_vector_document_envelope(
    width: f32,
    height: f32,
    clear_color: Option<ColorRgba>,
    xml_declaration: bool,
    defs: &str,
    write_body: impl FnOnce(&mut String),
    out: &mut String,
) {
    let w = viewport_edge(width);
    let h = viewport_edge(height);
    if xml_declaration {
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    }
    out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
    write_num(out, w);
    out.push_str("\" height=\"");
    write_num(out, h);
    out.push_str("\" viewBox=\"0 0 ");
    write_num(out, w);
    out.push(' ');
    write_num(out, h);
    // Surface matrices already contain their pivot. Scope CSS to the graphical leaves.
    out.push_str(r#"" class="nv-export"><style>:where(svg.nv-export :is(path,rect,circle,ellipse,line,polygon,polyline,image,use,text):not([transform],[transform-origin])){transform-box:fill-box;transform-origin:center}</style>"#);
    if !defs.is_empty() {
        out.push_str("<defs>");
        out.push_str(defs);
        out.push_str("</defs>");
    }
    if let Some(bg) = clear_color
        && bg.a > 0
    {
        out.push_str("<rect width=\"");
        write_num(out, w);
        out.push_str("\" height=\"");
        write_num(out, h);
        out.push('"');
        write_fill_attrs(out, bg);
        out.push_str("/>");
    }
    write_body(out);
    out.push_str("</svg>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_fragment_compacts_only_appended_tail_in_place() {
        // Put a forbidden char in the prefix to prove `write_fragment` never rescans or mutates
        // `out[..start]`, while stripping every XML-forbidden char from the newly appended tail.
        let mut out = String::from("<prefix>\x01é</prefix>");
        write_fragment(&mut out, |s| {
            s.push_str("<g>a\0b\x1fcé\u{fffe}سلام\u{ffff}🎉d</g>");
        });
        assert_eq!(out, "<prefix>\x01é</prefix><g>abcéسلام🎉d</g>");
    }
}
