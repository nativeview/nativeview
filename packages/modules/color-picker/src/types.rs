//! [`ColorPickerEvent`] ABI, zero-allocation hex color codecs, and hue-stepping helpers for
//! [`crate::ColorPicker`].

use nativeview_abi::{EventEnum, NvAbi};
use nativeview_store::Rgba;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Events emitted by the [`crate::ColorPicker`] table (`nv.color_picker`).
///
/// Inline payload word `payload[0]` carries the packed little-endian RGBA8888 `u32` word
/// (`r | g << 8 | b << 16 | a << 24`, matching [`Rgba::to_word`]), with alpha forced to `0xFF`
/// when `supports_alpha` is `false`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvColorPickerEvent", c_prefix = "NV_COLOR_PICKER_EVENT_")]
pub enum ColorPickerEvent {
    /// Live color update emitted during continuous picker interaction (e.g. Web `input`).
    Change = 0,
    /// Final committed color emitted when the picker interaction finishes (e.g. Web `change`).
    Commit = 1,
}

/// Enforces alpha semantics: preserves `color.a()` when `supports_alpha` is `true`, otherwise
/// forces alpha to `0xFF`.
#[inline]
pub const fn normalize_color_alpha(color: Rgba, supports_alpha: bool) -> Rgba {
    if supports_alpha {
        color
    } else {
        color.with_alpha(0xFF)
    }
}

/// Encodes `color` into a packed RGBA8888 `u32` payload word (`r | g<<8 | b<<16 | a<<24`),
/// forcing alpha to `0xFF` when `supports_alpha` is `false`.
#[inline]
pub const fn encode_color_payload(color: Rgba, supports_alpha: bool) -> u32 {
    normalize_color_alpha(color, supports_alpha).to_word()
}

/// Decodes a packed RGBA8888 `u32` payload word back into [`Rgba`].
#[inline]
pub const fn decode_color_payload(word: u32) -> Rgba {
    Rgba(word)
}

#[inline]
const fn write_hex_byte(b: u8, out: &mut [u8], pos: usize) {
    out[pos] = HEX_LOWER[(b >> 4) as usize];
    out[pos + 1] = HEX_LOWER[(b & 0x0F) as usize];
}

#[inline]
const fn parse_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
const fn parse_hex_byte(hi: u8, lo: u8) -> Option<u8> {
    match (parse_hex_nibble(hi), parse_hex_nibble(lo)) {
        (Some(h), Some(l)) => Some((h << 4) | l),
        _ => None,
    }
}

/// Formats `color` as lowercase `#rrggbb` into the stack buffer `buf` with zero heap allocations.
#[inline]
pub fn format_hex_rgb(color: Rgba, buf: &mut [u8; 7]) -> &str {
    buf[0] = b'#';
    write_hex_byte(color.r(), buf, 1);
    write_hex_byte(color.g(), buf, 3);
    write_hex_byte(color.b(), buf, 5);
    // SAFETY: Every byte written above is ASCII (`'#'` and `0..=9` / `a..=f`).
    unsafe { core::str::from_utf8_unchecked(buf) }
}

/// Formats `color` as lowercase `#rrggbbaa` into the stack buffer `buf` with zero heap allocations.
#[inline]
pub fn format_hex_rgba(color: Rgba, buf: &mut [u8; 9]) -> &str {
    buf[0] = b'#';
    write_hex_byte(color.r(), buf, 1);
    write_hex_byte(color.g(), buf, 3);
    write_hex_byte(color.b(), buf, 5);
    write_hex_byte(color.a(), buf, 7);
    // SAFETY: Every byte written above is ASCII (`'#'` and `0..=9` / `a..=f`).
    unsafe { core::str::from_utf8_unchecked(buf) }
}

/// Parses a CSS hex color string (`#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa`, case-insensitive)
/// into [`Rgba`] with zero heap allocations.
#[inline]
pub fn parse_hex_color(raw: &str) -> Option<Rgba> {
    let bytes = raw.trim().as_bytes();
    if bytes.first().copied() != Some(b'#') {
        return None;
    }
    let hex = &bytes[1..];
    match hex.len() {
        3 => {
            let r = parse_hex_nibble(hex[0])? * 17;
            let g = parse_hex_nibble(hex[1])? * 17;
            let b = parse_hex_nibble(hex[2])? * 17;
            Some(Rgba::rgb(r, g, b))
        }
        4 => {
            let r = parse_hex_nibble(hex[0])? * 17;
            let g = parse_hex_nibble(hex[1])? * 17;
            let b = parse_hex_nibble(hex[2])? * 17;
            let a = parse_hex_nibble(hex[3])? * 17;
            Some(Rgba::new(r, g, b, a))
        }
        6 => {
            let r = parse_hex_byte(hex[0], hex[1])?;
            let g = parse_hex_byte(hex[2], hex[3])?;
            let b = parse_hex_byte(hex[4], hex[5])?;
            Some(Rgba::rgb(r, g, b))
        }
        8 => {
            let r = parse_hex_byte(hex[0], hex[1])?;
            let g = parse_hex_byte(hex[2], hex[3])?;
            let b = parse_hex_byte(hex[4], hex[5])?;
            let a = parse_hex_byte(hex[6], hex[7])?;
            Some(Rgba::new(r, g, b, a))
        }
        _ => None,
    }
}

/// Converts `(h, s, v)` (`h` in `[0, 360)`, `s`/`v` in `[0, 1]`) and `alpha` to [`Rgba`].
#[inline]
pub fn hsv_to_rgba(hue_deg: f32, sat: f32, val: f32, alpha: u8) -> Rgba {
    let h = hue_deg.rem_euclid(360.0);
    let s = sat.clamp(0.0, 1.0);
    let v = val.clamp(0.0, 1.0);
    let c = v * s;
    let sector = h / 60.0;
    let x = c * (1.0 - ((sector % 2.0) - 1.0).abs());
    let m = v - c;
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
    Rgba::new(to_u8(r1), to_u8(g1), to_u8(b1), alpha)
}

/// Converts `color` into continuous `(hue_deg 0..360, sat 0..=1, val 0..=1)`.
#[inline]
pub fn rgba_to_hsv_f32(color: Rgba) -> (f32, f32, f32) {
    let r = f32::from(color.r()) / 255.0;
    let g = f32::from(color.g()) / 255.0;
    let b = f32::from(color.b()) / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let diff = max_c - min_c;

    let hue = if diff < 1e-6 {
        0.0
    } else if (max_c - r).abs() < 1e-6 {
        60.0 * (((g - b) / diff).rem_euclid(6.0))
    } else if (max_c - g).abs() < 1e-6 {
        60.0 * (((b - r) / diff) + 2.0)
    } else {
        60.0 * (((r - g) / diff) + 4.0)
    };
    let sat = if max_c < 1e-6 { 0.0 } else { diff / max_c };
    (hue, sat, max_c)
}

/// Converts `color` into integer `(hue_deg 0..360, sat_pct 0..=100, val_pct 0..=100)`.
#[inline]
pub fn rgba_to_hsv(color: Rgba) -> (u16, u8, u8) {
    let (hue, sat, val) = rgba_to_hsv_f32(color);
    (
        (hue.round() as u16) % 360,
        (sat * 100.0).round().clamp(0.0, 100.0) as u8,
        (val * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

/// Shifts the HSV hue of `color` by `delta_deg` degrees, preserving saturation, value, and alpha
/// (or forcing alpha to `0xFF` when `!supports_alpha`).
///
/// Achromatic inputs (e.g. black, gray, white) seed a vivid hue so keyboard and pointer nudges
/// always transition to a visible chromatic swatch.
#[inline]
pub fn nudge_color_hue(color: Rgba, delta_deg: f32, supports_alpha: bool) -> Rgba {
    let norm = normalize_color_alpha(color, supports_alpha);
    let (hue, sat, val) = rgba_to_hsv_f32(norm);
    if sat * val < 1e-4 {
        let seed_hue = if delta_deg >= 0.0 { 215.0 } else { 340.0 };
        return hsv_to_rgba(seed_hue, 0.78, 0.90, norm.a());
    }
    hsv_to_rgba(hue + delta_deg, sat, val, norm.a())
}
