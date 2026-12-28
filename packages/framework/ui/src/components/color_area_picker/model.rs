//! Pure HSVA color model, singularity-safe RGB/HSL/OKLCH conversions, CSS functional & hex
//! parsers, RTL-aware 2D keyboard transitions, and ARIA `aria-valuetext` formatters for
//! [`crate::ColorAreaPicker`].

use core::fmt::Write as _;
use nativeview_abi::ColorRgba;

/// Continuous HSVA color representation (`h` in `[0, 360]`, `s`/`v`/`a` in `[0, 1]`).
/// Preserves hue across `S = 0` / `V = 0` singularities and keeps `360.0°` at the slider end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorHsva {
    /// Hue angle in degrees `[0.0, 360.0]`.
    pub h: f32,
    /// Saturation in `[0.0, 1.0]`.
    pub s: f32,
    /// Value / brightness in `[0.0, 1.0]`.
    pub v: f32,
    /// Opacity in `[0.0, 1.0]`.
    pub a: f32,
}

impl Default for ColorHsva {
    fn default() -> Self {
        Self {
            h: 215.0,
            s: 0.78,
            v: 0.90,
            a: 1.0,
        }
    }
}

impl ColorHsva {
    /// Creates a sanitized [`ColorHsva`] clamped to canonical ranges (`NaN` / `Inf` -> `0.0`).
    #[inline]
    #[must_use]
    pub fn new(h: f32, s: f32, v: f32, a: f32) -> Self {
        let h_clean = if !h.is_finite() {
            0.0
        } else if (0.0..=360.0).contains(&h) {
            h
        } else {
            let m = h.rem_euclid(360.0);
            if m >= 360.0 { 0.0 } else { m }
        };
        let clamp01 = |x: f32| {
            if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Self {
            h: h_clean,
            s: clamp01(s),
            v: clamp01(v),
            a: clamp01(a),
        }
    }

    /// Converts this HSVA color to [`ColorRgba`].
    #[inline]
    #[must_use]
    pub fn to_rgba(self) -> ColorRgba {
        hsva_to_color_rgba(self)
    }

    /// Returns the pure saturated hue swatch (`S = 1, V = 1, A = 1`) for the 2D surface base.
    #[inline]
    #[must_use]
    pub fn pure_hue_rgba(self) -> ColorRgba {
        hsva_to_color_rgba(Self::new(self.h, 1.0, 1.0, 1.0))
    }

    /// Converts `rgba` into [`ColorHsva`], preserving `prev_hue` at achromatic singularities.
    #[must_use]
    pub fn from_rgba_preserving_hue(color: ColorRgba, prev_hue: f32) -> Self {
        color_rgba_to_hsva(color, prev_hue)
    }
}

/// Active textual input mode shown in [`crate::ColorAreaPicker`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ColorAreaFormat {
    /// CSS hex input (`#rrggbb` or `#rrggbbaa`).
    #[default]
    Hex,
    /// Numeric `R, G, B` (and optional `A%`) channel readout/editor.
    Rgb,
    /// CSS HSL (`H°, S%, L%`) readout/editor.
    Hsl,
    /// Perceptual OKLCH (`L%, C, H°`) readout/editor.
    Oklch,
}

impl ColorAreaFormat {
    /// Cycles through `Hex -> Rgb -> Hsl -> Oklch -> Hex`.
    #[inline]
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsl,
            Self::Hsl => Self::Oklch,
            Self::Oklch => Self::Hex,
        }
    }

    /// Short uppercase badge label for the format toggle button.
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Oklch => "OKLCH",
        }
    }
}

/// Which interactive control inside [`crate::ColorAreaPicker`] handled a keyboard gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorAreaControl {
    /// 2D Saturation × Brightness surface.
    Surface,
    /// 1D Hue slider (`0..=360°`).
    Hue,
    /// 1D Alpha / opacity slider (`0..=100%`).
    Alpha,
}

/// Semantic result of a keyboard event on a color-area control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorAreaKeyOutcome {
    /// Updated HSVA value after applying the key press.
    pub hsva: ColorHsva,
    /// Whether the key was recognized and should consume the event.
    pub handled: bool,
    /// Whether the value changed.
    pub changed: bool,
}

#[inline]
pub(crate) const fn pack_color_rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba::from_u32(u32::from_le_bytes([r, g, b, a]))
}

/// Converts [`ColorHsva`] to [`ColorRgba`] with exact rounding at endpoints (`360.0° == 0.0°`).
#[must_use]
pub fn hsva_to_color_rgba(hsva: ColorHsva) -> ColorRgba {
    let clean = ColorHsva::new(hsva.h, hsva.s, hsva.v, hsva.a);
    let h_mod = clean.h.rem_euclid(360.0);
    let c = clean.v * clean.s;
    let sector = h_mod / 60.0;
    let x = c * (1.0 - ((sector % 2.0) - 1.0).abs());
    let m = clean.v - c;
    let (r1, g1, b1) = if sector < 1.0 {
        (c, x, 0.0)
    } else if sector < 2.0 {
        (x, c, 0.0)
    } else if sector < 3.0 {
        (0.0, c, x)
    } else if sector < 4.0 {
        (0.0, x, c)
    } else if sector < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_u8 = |f: f32| ((f + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    let alpha = (clean.a * 255.0).round().clamp(0.0, 255.0) as u8;
    pack_color_rgba(to_u8(r1), to_u8(g1), to_u8(b1), alpha)
}

/// Converts [`ColorRgba`] to [`ColorHsva`], preserving `fallback_hue` at the HSV singularity.
#[must_use]
pub fn color_rgba_to_hsva(color: ColorRgba, fallback_hue: f32) -> ColorHsva {
    let (r, g, b, a) = (
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        f32::from(color.a) / 255.0,
    );
    let max_c = r.max(g).max(b);
    let diff = max_c - r.min(g).min(b);
    let hue = if diff < 1e-6 {
        if !fallback_hue.is_finite() {
            0.0
        } else if (0.0..=360.0).contains(&fallback_hue) {
            fallback_hue
        } else {
            fallback_hue.rem_euclid(360.0)
        }
    } else if (max_c - r).abs() < 1e-6 {
        60.0 * (((g - b) / diff).rem_euclid(6.0))
    } else if (max_c - g).abs() < 1e-6 {
        60.0 * (((b - r) / diff) + 2.0)
    } else {
        60.0 * (((r - g) / diff) + 4.0)
    };
    let sat = if max_c < 1e-6 { 0.0 } else { diff / max_c };
    ColorHsva::new(hue, sat, max_c, a)
}

/// Converts sRGB [`ColorRgba`] to `(h_deg [0..360), s [0..1], l [0..1], a [0..1])`.
#[must_use]
pub fn color_rgba_to_hsla(color: ColorRgba) -> (f32, f32, f32, f32) {
    let hsva = color_rgba_to_hsva(color, 0.0);
    let l = hsva.v * (1.0 - hsva.s * 0.5);
    let denom = l.min(1.0 - l);
    let s = if denom < 1e-6 {
        0.0
    } else {
        (hsva.v - l) / denom
    };
    (
        hsva.h.rem_euclid(360.0),
        s.clamp(0.0, 1.0),
        l.clamp(0.0, 1.0),
        hsva.a,
    )
}

/// Converts HSLA (`h` in degrees, `s`/`l`/`a` in `0..=1`) to [`ColorRgba`].
#[must_use]
pub fn hsla_to_color_rgba(h: f32, s: f32, l: f32, a: f32) -> ColorRgba {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let v = l + s * l.min(1.0 - l);
    let sv = if v < 1e-6 { 0.0 } else { 2.0 * (1.0 - l / v) };
    hsva_to_color_rgba(ColorHsva::new(h, sv, v, a))
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// Converts sRGB [`ColorRgba`] to perceptual OKLCH `(L [0..1], C >= 0, H [0..360), A [0..1])`.
#[must_use]
pub fn color_rgba_to_oklcha(color: ColorRgba) -> (f32, f32, f32, f32) {
    let (r, g, b) = (
        srgb_to_linear(f32::from(color.r) / 255.0),
        srgb_to_linear(f32::from(color.g) / 255.0),
        srgb_to_linear(f32::from(color.b) / 255.0),
    );
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let ok_l = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let ok_a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let ok_b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    let c = ok_a.hypot(ok_b);
    let h = if c < 1e-6 {
        0.0
    } else {
        ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0)
    };
    (
        ok_l.clamp(0.0, 1.0),
        c.max(0.0),
        h,
        f32::from(color.a) / 255.0,
    )
}

/// Converts OKLCH `(L [0..1], C >= 0, H_deg, A [0..1])` to gamut-clamped sRGB [`ColorRgba`].
#[must_use]
pub fn oklcha_to_color_rgba(ok_l: f32, c: f32, h_deg: f32, a: f32) -> ColorRgba {
    let rad = h_deg.to_radians();
    let (ok_a, ok_b) = (c.max(0.0) * rad.cos(), c.max(0.0) * rad.sin());
    let l_ = ok_l + 0.396_337_78 * ok_a + 0.215_803_76 * ok_b;
    let m_ = ok_l - 0.105_561_346 * ok_a - 0.063_854_17 * ok_b;
    let s_ = ok_l - 0.089_484_18 * ok_a - 1.291_485_5 * ok_b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    let to_u8 = |lin: f32| (linear_to_srgb(lin) * 255.0).round().clamp(0.0, 255.0) as u8;
    pack_color_rgba(
        to_u8(r),
        to_u8(g),
        to_u8(b),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Returns the 7 pure-spectrum hue rainbow stop colors (`0°..=360°` in `60°` steps).
#[must_use]
pub fn hue_rainbow_colors() -> [ColorRgba; 7] {
    [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0]
        .map(|h| hsva_to_color_rgba(ColorHsva::new(h, 1.0, 1.0, 1.0)))
}

/// Writes canonical lowercase hex (`#rrggbb` or `#rrggbbaa`) into `buf`, reusing capacity.
pub fn format_hex_into(buf: &mut String, color: ColorRgba, supports_alpha: bool) {
    buf.clear();
    let ColorRgba { r, g, b, a } = color;
    if supports_alpha && a < 255 {
        let _ = write!(buf, "#{r:02x}{g:02x}{b:02x}{a:02x}");
    } else {
        let _ = write!(buf, "#{r:02x}{g:02x}{b:02x}");
    }
}

/// Formats `color` as lowercase hex (`#rrggbb` or `#rrggbbaa`).
#[must_use]
pub fn format_hex_string(color: ColorRgba, supports_alpha: bool) -> String {
    let mut s = String::with_capacity(9);
    format_hex_into(&mut s, color, supports_alpha);
    s
}

/// Formats `color` in the requested [`ColorAreaFormat`] (`Hex`, `Rgb`, `Hsl`, or `Oklch`).
#[must_use]
pub fn format_color_in_format(
    color: ColorRgba,
    format: ColorAreaFormat,
    supports_alpha: bool,
) -> String {
    let mut out = String::with_capacity(32);
    let a_pct = ((f32::from(color.a) / 255.0) * 100.0).round() as u8;
    let show_a = supports_alpha && color.a < 255;
    match format {
        ColorAreaFormat::Hex => format_hex_into(&mut out, color, supports_alpha),
        ColorAreaFormat::Rgb => {
            if show_a {
                let _ = write!(out, "{}, {}, {}, {}%", color.r, color.g, color.b, a_pct);
            } else {
                let _ = write!(out, "{}, {}, {}", color.r, color.g, color.b);
            }
        }
        ColorAreaFormat::Hsl => {
            let (h, s, l, _) = color_rgba_to_hsla(color);
            let (hd, sp, lp, fn_name) = (
                h.round() as u16 % 360,
                (s * 100.0).round() as u8,
                (l * 100.0).round() as u8,
                "hsl",
            );
            if show_a {
                let _ = write!(out, "{fn_name}({hd} {sp}% {lp}% / {a_pct}%)");
            } else {
                let _ = write!(out, "{fn_name}({hd} {sp}% {lp}%)");
            }
        }
        ColorAreaFormat::Oklch => {
            let (l, c, h, _) = color_rgba_to_oklcha(color);
            let (lp, hd, fn_name) = ((l * 100.0).round() as u8, h.round() as u16 % 360, "oklch");
            if show_a {
                let _ = write!(out, "{fn_name}({lp}% {c:.3} {hd} / {a_pct}%)");
            } else {
                let _ = write!(out, "{fn_name}({lp}% {c:.3} {hd})");
            }
        }
    }
    out
}

fn parse_alpha_token(token: &str, supports_alpha: bool) -> Option<u8> {
    if !supports_alpha {
        return Some(255);
    }
    if let Some(pct) = token.strip_suffix('%') {
        let v = pct.parse::<f32>().ok()?;
        v.is_finite()
            .then_some(((v.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8)
    } else if token.contains('.') {
        let v = token.parse::<f32>().ok()?;
        v.is_finite()
            .then_some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
    } else {
        let raw = token.parse::<u16>().ok()?;
        if raw <= 1 {
            Some((raw as u8) * 255)
        } else if raw <= 255 {
            Some(raw as u8)
        } else {
            None
        }
    }
}

fn parse_angle_deg(token: &str) -> Option<f32> {
    let val = if let Some(s) = token.strip_suffix("deg") {
        s.parse::<f32>().ok()?
    } else if let Some(s) = token.strip_suffix("turn") {
        s.parse::<f32>().ok()? * 360.0
    } else if let Some(s) = token.strip_suffix("rad") {
        s.parse::<f32>().ok()?.to_degrees()
    } else {
        token.trim_end_matches('°').parse::<f32>().ok()?
    };
    val.is_finite().then_some(val)
}

fn parse_unit_or_pct(token: &str, scale_plain: f32) -> Option<f32> {
    let val = if let Some(p) = token.strip_suffix('%') {
        p.parse::<f32>().ok()? / 100.0
    } else {
        token.parse::<f32>().ok()? / scale_plain
    };
    val.is_finite().then_some(val)
}

/// Parses hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, bare hex), bare RGB tuples (`r, g, b`),
/// and CSS functional syntax (`rgb(...)`, `rgba(...)`, `hsl(...)`, `hsla(...)`, `oklch(...)`).
#[must_use]
pub fn parse_color_input(raw: &str, supports_alpha: bool) -> Option<ColorRgba> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let hex_body = s.strip_prefix('#').unwrap_or(s);
    if !hex_body.is_empty() && hex_body.bytes().all(|b| b.is_ascii_hexdigit()) {
        let parsed = parse_hex_digits(hex_body)?;
        return Some(if supports_alpha {
            parsed
        } else {
            parsed.with_alpha(255)
        });
    }
    if let (Some(open), Some(body_end)) = (s.find('('), s.strip_suffix(')')) {
        let name = s[..open].trim();
        let parts: Vec<&str> = body_end[open + 1..]
            .split(|c: char| c == ',' || c.is_ascii_whitespace() || c == '/')
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let a_u8 = match parts.get(3) {
            Some(t) => parse_alpha_token(t, supports_alpha)?,
            None => 255,
        };
        if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
            return Some(pack_color_rgba(
                parts[0].parse().ok()?,
                parts[1].parse().ok()?,
                parts[2].parse().ok()?,
                a_u8,
            ));
        }
        if name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla") {
            return Some(hsla_to_color_rgba(
                parse_angle_deg(parts[0])?,
                parse_unit_or_pct(parts[1], 100.0)?,
                parse_unit_or_pct(parts[2], 100.0)?,
                f32::from(a_u8) / 255.0,
            ));
        }
        if name.eq_ignore_ascii_case("oklch") {
            let l = parse_unit_or_pct(parts[0], 1.0)?;
            let c = parts[1].parse::<f32>().ok()?;
            if !c.is_finite() || c < 0.0 {
                return None;
            }
            return Some(oklcha_to_color_rgba(
                l,
                c,
                parse_angle_deg(parts[2])?,
                f32::from(a_u8) / 255.0,
            ));
        }
        return None;
    }
    let parts: Vec<&str> = s
        .split(|c: char| c == ',' || c.is_ascii_whitespace() || c == '/')
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 3 || parts.len() == 4 {
        let a = match parts.get(3) {
            Some(t) => parse_alpha_token(t, supports_alpha)?,
            None => 255,
        };
        return Some(pack_color_rgba(
            parts[0].parse().ok()?,
            parts[1].parse().ok()?,
            parts[2].parse().ok()?,
            a,
        ));
    }
    None
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn parse_hex_digits(hex: &str) -> Option<ColorRgba> {
    let b = hex.as_bytes();
    match b.len() {
        3 => Some(pack_color_rgba(
            hex_nibble(b[0])? * 17,
            hex_nibble(b[1])? * 17,
            hex_nibble(b[2])? * 17,
            255,
        )),
        4 => Some(pack_color_rgba(
            hex_nibble(b[0])? * 17,
            hex_nibble(b[1])? * 17,
            hex_nibble(b[2])? * 17,
            hex_nibble(b[3])? * 17,
        )),
        6 => Some(pack_color_rgba(
            hex_byte(b[0], b[1])?,
            hex_byte(b[2], b[3])?,
            hex_byte(b[4], b[5])?,
            255,
        )),
        8 => Some(pack_color_rgba(
            hex_byte(b[0], b[1])?,
            hex_byte(b[2], b[3])?,
            hex_byte(b[4], b[5])?,
            hex_byte(b[6], b[7])?,
        )),
        _ => None,
    }
}

pub use super::interaction::{
    apply_color_area_key, format_alpha_valuetext, format_hue_valuetext, format_surface_valuetext,
    hsva_from_alpha_norm, hsva_from_hue_norm, hsva_from_surface_norm, hue_name,
};
