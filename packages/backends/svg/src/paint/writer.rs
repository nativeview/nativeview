//! Compact numeric, color, XML attribute, and geometric path formatting helpers.

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::{PathVerb, emit_box_shape, emit_continuous_rrect};
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;

/// Maximum absolute coordinate emitted into path and geometry attributes.
pub(crate) const MAX_COORD_ABS: f32 = 1e6;

/// Circular quarter-arc cubic Bézier handle factor (`4/3 * tan(π/8)`).
const CIRCLE_KAPPA: f32 = 0.552_284_8;

/// Sanitizes a coordinate to a finite value within `[-MAX_COORD_ABS, MAX_COORD_ABS]`.
#[inline]
pub(crate) fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_COORD_ABS, MAX_COORD_ABS)
    } else {
        0.0
    }
}

/// Sanitizes a corner radius (`>= 0.0`, finite).
#[inline]
pub(crate) fn safe_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    }
}

/// Writes `v` rounded to at most 3 fractional digits without trailing zeros or `-0`.
#[inline]
pub(crate) fn write_num(out: &mut String, v: f32) {
    let clean = sanitize_coord(v);
    let scaled = (f64::from(clean) * 1000.0).round() as i64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    let neg = scaled < 0;
    let abs = scaled.unsigned_abs();
    let int_part = abs / 1000;
    let frac_part = (abs % 1000) as u32;
    if neg {
        out.push('-');
    }
    let _ = write!(out, "{int_part}");
    if frac_part != 0 {
        out.push('.');
        if frac_part % 100 == 0 {
            let _ = write!(out, "{}", frac_part / 100);
        } else if frac_part % 10 == 0 {
            let _ = write!(out, "{:02}", frac_part / 10);
        } else {
            let _ = write!(out, "{frac_part:03}");
        }
    }
}

/// Writes an opacity/alpha scalar in `[0, 1]` rounded to 4 decimal places without trailing zeros.
#[inline]
pub(crate) fn write_alpha(out: &mut String, a: f32) {
    let clamped = if a.is_finite() { a.clamp(0.0, 1.0) } else { 1.0 };
    let scaled = (f64::from(clamped) * 10_000.0).round() as u32;
    if scaled == 0 {
        out.push('0');
        return;
    }
    if scaled >= 10_000 {
        out.push('1');
        return;
    }
    out.push_str("0.");
    let mut digits = [
        b'0' + ((scaled / 1000) % 10) as u8,
        b'0' + ((scaled / 100) % 10) as u8,
        b'0' + ((scaled / 10) % 10) as u8,
        b'0' + (scaled % 10) as u8,
    ];
    let mut len = 4usize;
    while len > 1 && digits[len - 1] == b'0' {
        len -= 1;
    }
    for &b in &digits[..len] {
        out.push(b as char);
    }
    let _ = &mut digits;
}

/// Writes a font-unit coordinate rounded to 1 fractional digit without trailing `.0` or `-0`.
#[inline]
pub(crate) fn write_font_coord(out: &mut String, v: f32) {
    let clean = sanitize_coord(v);
    let scaled = (f64::from(clean) * 10.0).round() as i64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    let neg = scaled < 0;
    let abs = scaled.unsigned_abs();
    let int_part = abs / 10;
    let frac_part = (abs % 10) as u32;
    if neg {
        out.push('-');
    }
    let _ = write!(out, "{int_part}");
    if frac_part != 0 {
        out.push('.');
        out.push((b'0' + frac_part as u8) as char);
    }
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

/// Writes `#rrggbb` for `color`.
#[inline]
pub(crate) fn write_hex_rgb(out: &mut String, color: ColorRgba) {
    let _ = write!(out, "{}", color.hex_rgb());
}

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
        PathVerb::CubicTo {
            c1x,
            c1y,
            c2x,
            c2y,
            x,
            y,
        } => {
            out.push('C');
            write_num(out, c1x);
            out.push(' ');
            write_num(out, c1y);
            out.push(' ');
            write_num(out, c2x);
            out.push(' ');
            write_num(out, c2y);
            out.push(' ');
            write_num(out, x);
            out.push(' ');
            write_num(out, y);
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

/// Appends a closed circular or G2 continuous (squircle) rounded-rectangle subpath to `out`.
pub(crate) fn write_rrect_subpath(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
    first: &mut bool,
) {
    if !rect.is_finite_non_empty() {
        return;
    }
    let r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    if r <= 0.01 {
        write_rect_subpath(
            out,
            rect.x,
            rect.y,
            rect.x + rect.width,
            rect.y + rect.height,
            first,
        );
        return;
    }
    if curve == CornerCurve::Continuous {
        emit_continuous_rrect(rect.x, rect.y, rect.width, rect.height, r, |verb| {
            write_path_verb(out, verb, first);
        });
        return;
    }
    let kr = r * CIRCLE_KAPPA;
    let l = rect.x;
    let t = rect.y;
    let ri = rect.x + rect.width;
    let b = rect.y + rect.height;
    write_path_verb(out, PathVerb::MoveTo(l + r, t), first);
    write_path_verb(out, PathVerb::LineTo(ri - r, t), first);
    write_path_verb(
        out,
        PathVerb::CubicTo {
            c1x: ri - r + kr,
            c1y: t,
            c2x: ri,
            c2y: t + r - kr,
            x: ri,
            y: t + r,
        },
        first,
    );
    write_path_verb(out, PathVerb::LineTo(ri, b - r), first);
    write_path_verb(
        out,
        PathVerb::CubicTo {
            c1x: ri,
            c1y: b - r + kr,
            c2x: ri - r + kr,
            c2y: b,
            x: ri - r,
            y: b,
        },
        first,
    );
    write_path_verb(out, PathVerb::LineTo(l + r, b), first);
    write_path_verb(
        out,
        PathVerb::CubicTo {
            c1x: l + r - kr,
            c1y: b,
            c2x: l,
            c2y: b - r + kr,
            x: l,
            y: b - r,
        },
        first,
    );
    write_path_verb(out, PathVerb::LineTo(l, t + r), first);
    write_path_verb(
        out,
        PathVerb::CubicTo {
            c1x: l,
            c1y: t + r - kr,
            c2x: l + r - kr,
            c2y: t,
            x: l + r,
            y: t,
        },
        first,
    );
    write_path_verb(out, PathVerb::Close, first);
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
        out.push_str("<rect x=\"");
        write_num(out, rect.x);
        out.push_str("\" y=\"");
        write_num(out, rect.y);
        out.push_str("\" width=\"");
        write_num(out, rect.width);
        out.push_str("\" height=\"");
        write_num(out, rect.height);
        out.push('"');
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
    let is_id = (a - 1.0).abs() <= 1e-6
        && b.abs() <= 1e-6
        && c.abs() <= 1e-6
        && (d - 1.0).abs() <= 1e-6
        && tx.abs() <= 1e-4
        && ty.abs() <= 1e-4;
    if is_id {
        return;
    }
    let is_translate = (a - 1.0).abs() <= 1e-6
        && b.abs() <= 1e-6
        && c.abs() <= 1e-6
        && (d - 1.0).abs() <= 1e-6;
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
