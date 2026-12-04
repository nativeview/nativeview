//! Attribute value grammars of the static icon subset: numbers, lengths, number lists, paints,
//! opacities, and `transform` lists.

use nativeview_abi::num::parse_f32;

use super::named_colors::NAMED_COLORS;
use super::SvgMarkupError;
use crate::path_parser::{coord_valid, next_svg_number};
use crate::ColorRgba;

/// A `fill` / `stroke` value; `currentColor` resolves at the shape against the inherited `color`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PaintValue {
    None,
    CurrentColor,
    Color(ColorRgba),
}

/// 2D affine `[a, b, c, d, e, f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f` (SVG `matrix()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Affine(pub [f32; 6]);

impl Affine {
    pub(super) const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// `self ∘ next`: `next` applies to points first (SVG transform lists read left to right).
    pub(super) fn then(self, next: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [na, nb, nc, nd, ne, nf] = next.0;
        Self([
            a * na + c * nb,
            b * na + d * nb,
            a * nc + c * nd,
            b * nc + d * nd,
            a * ne + c * nf + e,
            b * ne + d * nf + f,
        ])
    }

    #[inline]
    pub(super) fn apply(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// The uniform stroke scale of a similarity transform (rotation, uniform scale, mirroring,
    /// translation), `None` for anisotropic ones (non-uniform scale, skew), whose strokes no
    /// renderer can draw as one width.
    pub(super) fn similarity_scale(self) -> Option<f32> {
        let [a, b, c, d, ..] = self.0;
        let (sx, sy) = (a * a + b * b, c * c + d * d);
        let tolerance = 1e-4 * sx.max(sy);
        ((sx - sy).abs() <= tolerance && (a * c + b * d).abs() <= tolerance).then(|| sx.sqrt())
    }
}

pub(super) fn invalid(attribute: &str, value: &str) -> SvgMarkupError {
    SvgMarkupError::InvalidValue { attribute: attribute.to_owned(), value: value.to_owned() }
}

/// A user-space length: a plain number or `px` (the icon subset has no viewport-relative units)
/// within the picture coordinate range.
pub(super) fn length(attribute: &str, value: &str) -> Result<f32, SvgMarkupError> {
    let v = value.trim();
    let v = v.strip_suffix("px").unwrap_or(v);
    parse_f32(v).filter(|n| coord_valid(*n)).ok_or_else(|| invalid(attribute, value))
}

/// A [`length`] that SVG defines as an error when negative (`r`, `rx`, `width`, `stroke-width`).
pub(super) fn non_negative_length(attribute: &str, value: &str) -> Result<f32, SvgMarkupError> {
    length(attribute, value).and_then(|n| if n >= 0.0 { Ok(n) } else { Err(invalid(attribute, value)) })
}

/// A whitespace/comma separated number list (`viewBox`, `points`), fully consumed.
pub(super) fn number_list(attribute: &str, value: &str) -> Result<Vec<f32>, SvgMarkupError> {
    let bytes = value.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while let Some(n) = next_svg_number(bytes, &mut i) {
        out.push(n);
    }
    let rest = &value[i..];
    if rest.bytes().all(|b| b.is_ascii_whitespace() || b == b',') {
        Ok(out)
    } else {
        Err(invalid(attribute, value))
    }
}

/// `opacity`-style value: a number or percentage, clamped to `[0, 1]`.
pub(super) fn opacity(attribute: &str, value: &str) -> Result<f32, SvgMarkupError> {
    let v = value.trim();
    let n = match v.strip_suffix('%') {
        Some(pct) => parse_f32(pct).map(|p| p / 100.0),
        None => parse_f32(v),
    };
    n.filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 1.0)).ok_or_else(|| invalid(attribute, value))
}

/// `none`, `currentColor`, `transparent`, `#rgb[a]`, `#rrggbb[aa]`, `rgb()/rgba()`, or a named
/// color. Paint servers (`url(#gradient)`) are not part of the icon subset and are rejected.
pub(super) fn paint(attribute: &str, value: &str) -> Result<PaintValue, SvgMarkupError> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("none") {
        return Ok(PaintValue::None);
    }
    if v.eq_ignore_ascii_case("currentColor") {
        return Ok(PaintValue::CurrentColor);
    }
    color(v).map(PaintValue::Color).ok_or_else(|| invalid(attribute, value))
}

/// A concrete color (the `color` property: no `none`, no `currentColor` self-reference).
pub(super) fn color(v: &str) -> Option<ColorRgba> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("transparent") {
        return Some(ColorRgba::TRANSPARENT);
    }
    if let Some(hex) = v.strip_prefix('#') {
        return hex_color(hex);
    }
    if let Some(args) = function_args(v, "rgba").or_else(|| function_args(v, "rgb")) {
        return rgb_function(args);
    }
    let rgb = NAMED_COLORS.iter().find(|(name, _)| v.eq_ignore_ascii_case(name))?.1;
    let [b, g, r, _] = rgb.to_le_bytes();
    Some(ColorRgba::rgb(r, g, b))
}

fn hex_color(hex: &str) -> Option<ColorRgba> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 | 4 => {
            let short = |i| digit(i).map(|d| d * 17);
            let a = if hex.len() == 4 { short(3)? } else { 255 };
            Some(ColorRgba::rgba(short(0)?, short(1)?, short(2)?, a))
        }
        6 | 8 => {
            let a = if hex.len() == 8 { pair(6)? } else { 255 };
            Some(ColorRgba::rgba(pair(0)?, pair(2)?, pair(4)?, a))
        }
        _ => None,
    }
}

/// The inside of `name( ... )` (case-insensitive name), when `v` is that function.
fn function_args<'a>(v: &'a str, name: &str) -> Option<&'a str> {
    let head = v.get(..name.len())?;
    if !head.eq_ignore_ascii_case(name) {
        return None;
    }
    v[name.len()..].trim_start().strip_prefix('(')?.strip_suffix(')')
}

/// `rgb(r, g, b[, a])` / `rgb(r g b [/ a])` with 0–255 or percentage channels and 0–1 / % alpha.
fn rgb_function(args: &str) -> Option<ColorRgba> {
    let parts: Vec<&str> =
        args.split(|c: char| c == ',' || c == '/' || c.is_ascii_whitespace()).filter(|p| !p.is_empty()).collect();
    let channel = |p: &str| -> Option<u8> {
        let n = match p.strip_suffix('%') {
            Some(pct) => parse_f32(pct)? * 2.55,
            None => parse_f32(p)?,
        };
        n.is_finite().then(|| n.clamp(0.0, 255.0).round() as u8)
    };
    let (r, g, b) = (channel(parts.first()?)?, channel(parts.get(1)?)?, channel(parts.get(2)?)?);
    let a = match parts.get(3) {
        Some(p) => (opacity("rgb", p).ok()? * 255.0).round() as u8,
        None => 255,
    };
    (parts.len() <= 4).then_some(ColorRgba::rgba(r, g, b, a))
}

/// An SVG `transform` list: `matrix`, `translate`, `scale`, `rotate` (with optional center),
/// `skewX`, `skewY`, composed left to right.
pub(super) fn transform(attribute: &str, value: &str) -> Result<Affine, SvgMarkupError> {
    let err = || invalid(attribute, value);
    let bytes = value.as_bytes();
    let mut i = 0usize;
    let mut out = Affine::IDENTITY;
    loop {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i == bytes.len() {
            return Ok(out);
        }
        let name_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let name = &value[name_start..i];
        let open = value[i..].find('(').ok_or_else(err)?;
        if !value[i..i + open].trim().is_empty() {
            return Err(err());
        }
        let close = value[i + open..].find(')').ok_or_else(err)? + i + open;
        let args = number_list(attribute, &value[i + open + 1..close])?;
        i = close + 1;
        let step = match (name, args.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => Affine([a, b, c, d, e, f]),
            ("translate", &[tx]) => Affine([1.0, 0.0, 0.0, 1.0, tx, 0.0]),
            ("translate", &[tx, ty]) => Affine([1.0, 0.0, 0.0, 1.0, tx, ty]),
            ("scale", &[s]) => Affine([s, 0.0, 0.0, s, 0.0, 0.0]),
            ("scale", &[sx, sy]) => Affine([sx, 0.0, 0.0, sy, 0.0, 0.0]),
            ("rotate", &[deg]) => rotation(deg),
            ("rotate", &[deg, cx, cy]) => Affine([1.0, 0.0, 0.0, 1.0, cx, cy])
                .then(rotation(deg))
                .then(Affine([1.0, 0.0, 0.0, 1.0, -cx, -cy])),
            ("skewX", &[deg]) => Affine([1.0, 0.0, deg.to_radians().tan(), 1.0, 0.0, 0.0]),
            ("skewY", &[deg]) => Affine([1.0, deg.to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return Err(err()),
        };
        out = out.then(step);
        if !out.0.iter().all(|v| v.is_finite()) {
            return Err(err());
        }
    }
}

fn rotation(deg: f32) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    Affine([c, s, -s, c, 0.0, 0.0])
}
