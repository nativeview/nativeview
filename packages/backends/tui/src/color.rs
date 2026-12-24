//! Terminal color depth detection, RGBA alpha compositing, and RGB -> xterm-256 / ANSI-16
//! palette quantization.

use nativeview_abi::contains_ignore_ascii_case;
use nativeview_abi::ColorRgba;
pub use nativeview_abi::{
    wcag_contrast_ratio as contrast_ratio, wcag_relative_luminance as relative_luminance,
};
use nativeview_store::Rgba;
use nativeview_tables::tables::BlendMode;

/// Supported color depth of the target terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorDepth {
    /// Emit no SGR foreground/background color codes (`NO_COLOR` or `dumb`).
    NoColor,
    /// Standard 16-color ANSI palette (SGR 30-37, 90-97, 40-47, 100-107).
    Ansi16,
    /// xterm 256-color indexed palette (`38;5;n` / `48;5;n`).
    Ansi256,
    /// 24-bit RGB truecolor (`38;2;r;g;b` / `48;2;r;g;b`).
    #[default]
    TrueColor,
}

impl ColorDepth {
    /// Detects terminal color capability from standard environment variables (`NO_COLOR`,
    /// `COLORTERM`, `TERM`, `WT_SESSION`).
    pub fn detect_from_env() -> Self {
        Self::detect_with(|k| std::env::var(k).ok())
    }

    /// Pure detection helper parameterized by an environment lookup function (for unit tests).
    pub fn detect_with<F>(mut get: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        if get("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            return Self::NoColor;
        }
        if let Some(ct) = get("COLORTERM")
            && (contains_ignore_ascii_case(&ct, "truecolor") || contains_ignore_ascii_case(&ct, "24bit"))
        {
            return Self::TrueColor;
        }
        if get("WT_SESSION").is_some_and(|v| !v.is_empty()) {
            return Self::TrueColor;
        }
        if let Some(term) = get("TERM") {
            if term.is_empty() || term.eq_ignore_ascii_case("dumb") {
                return Self::NoColor;
            }
            if contains_ignore_ascii_case(&term, "direct")
                || contains_ignore_ascii_case(&term, "truecolor")
                || contains_ignore_ascii_case(&term, "kitty")
                || contains_ignore_ascii_case(&term, "ghostty")
                || contains_ignore_ascii_case(&term, "wezterm")
                || contains_ignore_ascii_case(&term, "alacritty")
            {
                return Self::TrueColor;
            }
            if contains_ignore_ascii_case(&term, "256color") {
                return Self::Ansi256;
            }
            return Self::Ansi16;
        }
        Self::Ansi16
    }
}

/// Compact terminal cell color (4 bytes, strictly `Copy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TermColor {
    /// Terminal default foreground or background (`SGR 39` / `SGR 49`).
    #[default]
    Reset,
    /// 24-bit sRGB color.
    Rgb(u8, u8, u8),
    /// xterm 256-color palette index (`0..=255`).
    Indexed(u8),
    /// Standard 16-color ANSI palette index (`0..=15`, `0..8` normal, `8..16` bright).
    Ansi(u8),
}

impl TermColor {
    /// Converts an opaque or premultiplied [`ColorRgba`] into [`TermColor::Rgb`].
    #[inline]
    pub const fn from_rgba(c: ColorRgba) -> Self {
        Self::Rgb(c.r, c.g, c.b)
    }

    /// Returns the RGB triple represented by this color (if known).
    #[inline]
    pub const fn to_rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Reset => None,
            Self::Rgb(r, g, b) => Some((r, g, b)),
            Self::Indexed(idx) => Some(xterm256_to_rgb(idx)),
            Self::Ansi(idx) => Some(ansi16_to_rgb(idx & 0x0F)),
        }
    }

    /// Downgrades this color to fit within `depth`.
    #[inline]
    pub fn downgrade(self, depth: ColorDepth) -> Self {
        match (self, depth) {
            (Self::Reset, _) | (_, ColorDepth::NoColor) => Self::Reset,
            (c, ColorDepth::TrueColor) => c,
            (Self::Rgb(r, g, b), ColorDepth::Ansi256) => Self::Indexed(rgb_to_xterm256(r, g, b)),
            (Self::Indexed(i), ColorDepth::Ansi256) => Self::Indexed(i),
            (Self::Ansi(i), ColorDepth::Ansi256) => Self::Ansi(i & 0x0F),
            (Self::Rgb(r, g, b), ColorDepth::Ansi16) => Self::Ansi(rgb_to_ansi16(r, g, b)),
            (Self::Indexed(i), ColorDepth::Ansi16) => {
                if i < 16 {
                    Self::Ansi(i)
                } else {
                    let (r, g, b) = xterm256_to_rgb(i);
                    Self::Ansi(rgb_to_ansi16(r, g, b))
                }
            }
            (Self::Ansi(i), ColorDepth::Ansi16) => Self::Ansi(i & 0x0F),
        }
    }
}

/// Converts a store [`Rgba`] color into an ABI [`ColorRgba`].
#[inline]
pub const fn rgba_to_color(c: Rgba) -> ColorRgba {
    ColorRgba::from_u32(c.to_word())
}

/// Scales `color.a` by `opacity` (clamped to `[0.0, 1.0]`).
#[inline]
pub fn apply_opacity(color: ColorRgba, opacity: f32) -> ColorRgba {
    if opacity >= 1.0 {
        return color;
    }
    if opacity <= 0.0 || !opacity.is_finite() {
        return ColorRgba::rgba(color.r, color.g, color.b, 0);
    }
    let a = ((f32::from(color.a) * opacity).round()).clamp(0.0, 255.0) as u8;
    ColorRgba::rgba(color.r, color.g, color.b, a)
}

/// Ensures a focus-ring stroke color has at least `3.0:1` contrast against `bg`, brightening it
/// on dark backgrounds or darkening it on light backgrounds when needed.
#[inline]
pub fn ensure_focus_contrast(fg: ColorRgba, bg: ColorRgba) -> ColorRgba {
    if contrast_ratio(fg, bg) >= 3.0 {
        return fg;
    }
    if relative_luminance(bg) < 0.25 {
        ColorRgba::rgba(125, 211, 252, 255)
    } else {
        ColorRgba::rgba(15, 23, 42, 255)
    }
}

/// Composites straight-alpha `src` over opaque/straight-alpha `dst` (Porter-Duff src-over).
#[inline]
pub const fn blend_over(src: ColorRgba, dst: ColorRgba) -> ColorRgba {
    if src.a == 255 {
        return src;
    }
    if src.a == 0 {
        return dst;
    }
    let sa = src.a as u32;
    let inv = 255 - sa;
    let r = (src.r as u32 * sa + dst.r as u32 * inv + 127) / 255;
    let g = (src.g as u32 * sa + dst.g as u32 * inv + 127) / 255;
    let b = (src.b as u32 * sa + dst.b as u32 * inv + 127) / 255;
    let a = sa + ((dst.a as u32 * inv + 127) / 255);
    ColorRgba::rgba(r as u8, g as u8, b as u8, if a > 255 { 255 } else { a as u8 })
}

#[inline]
fn blend_channel(cb: f32, cs: f32, mode: BlendMode) -> f32 {
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Multiply => cb * cs,
        BlendMode::Screen => cb + cs - cb * cs,
        BlendMode::Overlay => if cb <= 0.5 { 2.0 * cb * cs } else { 1.0 - 2.0 * (1.0 - cb) * (1.0 - cs) },
        BlendMode::Darken => cb.min(cs),
        BlendMode::Lighten => cb.max(cs),
        BlendMode::ColorDodge => if cb <= 0.0 { 0.0 } else if cs >= 1.0 { 1.0 } else { (cb / (1.0 - cs)).min(1.0) },
        BlendMode::ColorBurn => if cb >= 1.0 { 1.0 } else if cs <= 0.0 { 0.0 } else { 1.0 - ((1.0 - cb) / cs).min(1.0) },
        BlendMode::HardLight => if cs <= 0.5 { 2.0 * cb * cs } else { 1.0 - 2.0 * (1.0 - cb) * (1.0 - cs) },
        BlendMode::SoftLight => {
            if cs <= 0.5 {
                cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
            } else {
                let d = if cb <= 0.25 { ((16.0 * cb - 12.0) * cb + 4.0) * cb } else { cb.sqrt() };
                cb + (2.0 * cs - 1.0) * (d - cb)
            }
        }
        BlendMode::Difference => (cb - cs).abs(),
        BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
        BlendMode::PlusLighter => (cb + cs).min(1.0),
        _ => cs,
    }
}

#[inline]
fn rgb_lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

#[inline]
fn rgb_sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn clip_color(mut c: [f32; 3]) -> [f32; 3] {
    let l = rgb_lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 && l > n {
        for ch in &mut c { *ch = l + ((*ch - l) * l) / (l - n); }
    }
    if x > 1.0 && x > l {
        for ch in &mut c { *ch = l + ((*ch - l) * (1.0 - l)) / (x - l); }
    }
    [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - rgb_lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mut idx = [0usize, 1, 2];
    if c[idx[0]] > c[idx[1]] { idx.swap(0, 1); }
    if c[idx[1]] > c[idx[2]] { idx.swap(1, 2); }
    if c[idx[0]] > c[idx[1]] { idx.swap(0, 1); }
    let mut out = [0.0f32; 3];
    let min_v = c[idx[0]];
    let mid_v = c[idx[1]];
    let max_v = c[idx[2]];
    if max_v > min_v {
        out[idx[1]] = ((mid_v - min_v) * s) / (max_v - min_v);
        out[idx[2]] = s;
    }
    out
}

/// Composites `src` over `dst` using W3C Compositing & Blending Level 1 `mode`.
pub fn blend_mode_rgba(src: ColorRgba, dst: ColorRgba, mode: BlendMode) -> ColorRgba {
    if mode.is_normal() {
        return blend_over(src, dst);
    }
    if src.a == 0 {
        return dst;
    }
    let sa = f32::from(src.a) / 255.0;
    let da = f32::from(dst.a) / 255.0;
    let s = [f32::from(src.r) / 255.0, f32::from(src.g) / 255.0, f32::from(src.b) / 255.0];
    let b = [f32::from(dst.r) / 255.0, f32::from(dst.g) / 255.0, f32::from(dst.b) / 255.0];
    if mode == BlendMode::PlusLighter {
        let out_a = (sa + da).min(1.0);
        let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let ch = |i: usize| {
            let premul = (s[i] * sa + b[i] * da).min(1.0);
            if out_a > 1e-6 { premul / out_a } else { 0.0 }
        };
        return ColorRgba::rgba(to_u8(ch(0)), to_u8(ch(1)), to_u8(ch(2)), to_u8(out_a));
    }
    let blended = match mode {
        BlendMode::Hue => set_lum(set_sat(s, rgb_sat(b)), rgb_lum(b)),
        BlendMode::Saturation => set_lum(set_sat(b, rgb_sat(s)), rgb_lum(b)),
        BlendMode::Color => set_lum(s, rgb_lum(b)),
        BlendMode::Luminosity => set_lum(b, rgb_lum(s)),
        _ => [
            blend_channel(b[0], s[0], mode),
            blend_channel(b[1], s[1], mode),
            blend_channel(b[2], s[2], mode),
        ],
    };
    let out_a = sa + da * (1.0 - sa);
    let mix = |i: usize| {
        let cs = (1.0 - da) * s[i] + da * blended[i];
        let num = sa * cs + da * (1.0 - sa) * b[i];
        if out_a > 1e-6 { num / out_a } else { 0.0 }
    };
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    ColorRgba::rgba(to_u8(mix(0)), to_u8(mix(1)), to_u8(mix(2)), to_u8(out_a))
}

/// Picks a high-contrast foreground ink (`#0F172A` or `#FFFFFF`) over `bg`.
#[inline]
pub fn contrasting_ink(bg: ColorRgba) -> ColorRgba {
    let dark = ColorRgba::rgb(0x0F, 0x17, 0x2A);
    if contrast_ratio(dark, bg) >= contrast_ratio(ColorRgba::WHITE, bg) {
        dark
    } else {
        ColorRgba::WHITE
    }
}

/// High-contrast muted-slate glyph color for terminal tracks, dividers, and disabled labels
/// (`>= 3.8:1` against Light `#FFFFFF`/`#E2E8F0` and Dark `#1E293B`/`#0F172A` surfaces).
#[inline]
pub const fn muted_glyph_color(is_dark: bool) -> ColorRgba {
    if is_dark {
        ColorRgba::rgb(148, 163, 184)
    } else {
        ColorRgba::rgb(100, 116, 139)
    }
}

/// Adjusts `fg` luminance toward black (on light `bg`) or white (on dark `bg`) while preserving
/// hue until WCAG contrast against `bg` is at least `min_ratio`. Returns `fg` unchanged when it
/// already satisfies `min_ratio`.
pub fn ensure_min_contrast(fg: ColorRgba, bg: ColorRgba, min_ratio: f32) -> ColorRgba {
    if fg.a == 0 || contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let darken = relative_luminance(bg) >= 0.25;
    let mix = |t: f32| -> ColorRgba {
        let ch = |c: u8| -> u8 {
            let v = if darken {
                f32::from(c) * (1.0 - t)
            } else {
                f32::from(c) + (255.0 - f32::from(c)) * t
            };
            v.round().clamp(0.0, 255.0) as u8
        };
        ColorRgba::rgba(ch(fg.r), ch(fg.g), ch(fg.b), fg.a)
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..8 {
        let mid = (lo + hi) * 0.5;
        if contrast_ratio(mix(mid), bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let adjusted = mix(hi);
    if contrast_ratio(adjusted, bg) >= min_ratio {
        adjusted
    } else {
        contrasting_ink(bg)
    }
}

/// Standard 6-level xterm color cube channel values.
const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Canonical sRGB palette for the 16 ANSI colors (`0..=15`).
const ANSI16_RGB: [(u8, u8, u8); 16] = [
    (0, 0, 0),       // 0: Black
    (187, 0, 0),     // 1: Red
    (0, 187, 0),     // 2: Green
    (187, 187, 0),   // 3: Yellow
    (0, 0, 187),     // 4: Blue
    (187, 0, 187),   // 5: Magenta
    (0, 187, 187),   // 6: Cyan
    (187, 187, 187), // 7: White (light gray)
    (85, 85, 85),    // 8: Bright Black (dark gray)
    (255, 85, 85),   // 9: Bright Red
    (85, 255, 85),   // 10: Bright Green
    (255, 255, 85),  // 11: Bright Yellow
    (85, 85, 255),   // 12: Bright Blue
    (255, 85, 255),  // 13: Bright Magenta
    (85, 255, 255),  // 14: Bright Cyan
    (255, 255, 255), // 15: Bright White
];

/// Converts an ANSI-16 index (`0..=15`) to canonical sRGB.
#[inline]
pub const fn ansi16_to_rgb(idx: u8) -> (u8, u8, u8) {
    ANSI16_RGB[(idx & 0x0F) as usize]
}

/// Converts an xterm-256 palette index (`0..=255`) to sRGB.
#[inline]
pub const fn xterm256_to_rgb(idx: u8) -> (u8, u8, u8) {
    if idx < 16 {
        ansi16_to_rgb(idx)
    } else if idx < 232 {
        let v = idx - 16;
        let r = CUBE_LEVELS[(v / 36) as usize];
        let g = CUBE_LEVELS[((v / 6) % 6) as usize];
        let b = CUBE_LEVELS[(v % 6) as usize];
        (r, g, b)
    } else {
        let gray = 8 + (idx - 232) * 10;
        (gray, gray, gray)
    }
}

/// Perceptually weighted sRGB distance squared (redmean approximation, zero-alloc integer math).
#[inline]
const fn perceptual_dist_sq(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u64 {
    let rmean = (r1 as i64 + r2 as i64) / 2;
    let dr = r1 as i64 - r2 as i64;
    let dg = g1 as i64 - g2 as i64;
    let db = b1 as i64 - b2 as i64;
    let wr = 512 + rmean;
    let wb = 767 - rmean;
    (((wr * dr * dr) >> 8) + 4 * dg * dg + ((wb * db * db) >> 8)) as u64
}

/// Quantizes a 24-bit RGB triple to the nearest xterm-256 index (`16..=255`, avoiding user-themed
/// `0..=15` slots so quantized colors stay predictable across terminal themes).
pub const fn rgb_to_xterm256(r: u8, g: u8, b: u8) -> u8 {
    let ri = nearest_cube_level(r);
    let gi = nearest_cube_level(g);
    let bi = nearest_cube_level(b);
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;
    let (cr, cg, cb) = (
        CUBE_LEVELS[ri as usize],
        CUBE_LEVELS[gi as usize],
        CUBE_LEVELS[bi as usize],
    );
    let cube_dist = perceptual_dist_sq(r, g, b, cr, cg, cb);

    // Evaluate nearest 24-step grayscale ramp entry (`232..=255`, values `8, 18, ..., 238`).
    let luma = ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114 + 500) / 1000) as i32;
    let gray_step = if luma <= 8 {
        0
    } else if luma >= 238 {
        23
    } else {
        (luma - 8 + 5) / 10
    };
    let gray_val = (8 + gray_step * 10) as u8;
    let gray_idx = (232 + gray_step) as u8;
    let gray_dist = perceptual_dist_sq(r, g, b, gray_val, gray_val, gray_val);

    if gray_dist < cube_dist {
        gray_idx
    } else {
        cube_idx
    }
}

#[inline]
const fn nearest_cube_level(c: u8) -> u8 {
    if c < 48 {
        0
    } else if c < 115 {
        1
    } else {
        let idx = (c as usize - 35) / 40;
        if idx > 5 { 5 } else { idx as u8 }
    }
}

/// Quantizes a 24-bit RGB triple to the nearest standard ANSI-16 color (`0..=15`).
pub const fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> u8 {
    let mut best = 0u8;
    let mut best_dist = u64::MAX;
    let mut i = 0usize;
    while i < 16 {
        let (pr, pg, pb) = ANSI16_RGB[i];
        let d = perceptual_dist_sq(r, g, b, pr, pg, pb);
        if d < best_dist {
            best_dist = d;
            best = i as u8;
        }
        i += 1;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_color_depth_detection() {
        assert_eq!(
            ColorDepth::detect_with(|k| match k {
                "NO_COLOR" => Some("1".into()),
                "COLORTERM" => Some("truecolor".into()),
                _ => None,
            }),
            ColorDepth::NoColor
        );
        assert_eq!(
            ColorDepth::detect_with(|k| (k == "COLORTERM").then(|| "24bit".into())),
            ColorDepth::TrueColor
        );
        assert_eq!(
            ColorDepth::detect_with(|k| (k == "TERM").then(|| "xterm-256color".into())),
            ColorDepth::Ansi256
        );
        assert_eq!(
            ColorDepth::detect_with(|k| (k == "TERM").then(|| "xterm".into())),
            ColorDepth::Ansi16
        );
        assert_eq!(
            ColorDepth::detect_with(|k| (k == "TERM").then(|| "dumb".into())),
            ColorDepth::NoColor
        );
    }

    #[test]
    fn quantizer_exact_endpoints_and_gray_ramp() {
        assert_eq!(rgb_to_xterm256(0, 0, 0), 16);
        assert_eq!(rgb_to_xterm256(255, 255, 255), 231);
        assert_eq!(rgb_to_xterm256(255, 0, 0), 196);
        assert_eq!(rgb_to_xterm256(0, 255, 0), 46);
        assert_eq!(rgb_to_xterm256(0, 0, 255), 21);
        assert_eq!(rgb_to_xterm256(128, 128, 128), 244);

        assert_eq!(rgb_to_ansi16(0, 0, 0), 0);
        assert_eq!(rgb_to_ansi16(255, 255, 255), 15);
        assert_eq!(rgb_to_ansi16(250, 70, 70), 9);
        assert_eq!(rgb_to_ansi16(0, 180, 0), 2);
    }

    #[test]
    fn blend_over_and_opacity() {
        let bg = ColorRgba::rgba(0, 0, 0, 255);
        let fg = apply_opacity(ColorRgba::rgba(200, 100, 50, 255), 0.5);
        let mixed = blend_over(fg, bg);
        assert!((mixed.r as i16 - 100).abs() <= 1);
        assert!((mixed.g as i16 - 50).abs() <= 1);
        assert!((mixed.b as i16 - 25).abs() <= 1);
        assert_eq!(mixed.a, 255);
    }

    #[test]
    fn contrast_helpers_enforce_wcag_ratios() {
        let light_bg = ColorRgba::WHITE;
        let dark_bg = ColorRgba::rgb(30, 41, 59);
        assert!(contrast_ratio(muted_glyph_color(false), light_bg) >= 4.5);
        assert!(contrast_ratio(muted_glyph_color(true), dark_bg) >= 4.5);
        let cyan = ColorRgba::rgb(0x11, 0xBF, 0xF0);
        let adj_light = ensure_min_contrast(cyan, light_bg, 3.0);
        assert!(contrast_ratio(adj_light, light_bg) >= 3.0);
        assert_eq!(ensure_min_contrast(cyan, dark_bg, 3.0), cyan);
        assert_eq!(contrasting_ink(ColorRgba::rgb(37, 99, 235)), ColorRgba::WHITE);
        assert_eq!(contrasting_ink(ColorRgba::WHITE), ColorRgba::rgb(0x0F, 0x17, 0x2A));
        for bg in [
            ColorRgba::BLACK,
            ColorRgba::WHITE,
            ColorRgba::rgb(37, 99, 235),
            ColorRgba::rgb(59, 130, 246),
            ColorRgba::rgb(96, 165, 250),
            ColorRgba::rgb(250, 204, 21),
            ColorRgba::rgb(128, 128, 128),
        ] {
            let ink = contrasting_ink(bg);
            assert!(
                contrast_ratio(ink, bg) >= 4.5,
                "contrasting_ink({bg:?}) = {ink:?} ratio={:.2}",
                contrast_ratio(ink, bg)
            );
        }
        let dark_focus_bg = ColorRgba::rgb(15, 23, 42);
        let dark_fg = ColorRgba::rgb(30, 41, 59);
        assert!(contrast_ratio(ensure_focus_contrast(dark_fg, dark_focus_bg), dark_focus_bg) >= 3.0);
        let light_fg = ColorRgba::rgb(241, 245, 249);
        assert!(contrast_ratio(ensure_focus_contrast(light_fg, light_bg), light_bg) >= 3.0);
    }

    #[test]
    fn blend_mode_rgba_matches_w3c_formulas() {
        let gray = ColorRgba::rgb(128, 128, 128);
        let red = ColorRgba::rgb(255, 0, 0);
        let mul = blend_mode_rgba(red, gray, BlendMode::Multiply);
        assert!((mul.r as i16 - 128).abs() <= 1 && mul.g == 0 && mul.b == 0);

        let diff = blend_mode_rgba(ColorRgba::WHITE, ColorRgba::rgb(0, 0, 255), BlendMode::Difference);
        assert_eq!((diff.r, diff.g, diff.b), (255, 255, 0));

        let scr = blend_mode_rgba(ColorRgba::rgb(128, 0, 0), gray, BlendMode::Screen);
        assert!((scr.r as i16 - 192).abs() <= 2 && scr.g == 128 && scr.b == 128);

        let plus = blend_mode_rgba(ColorRgba::rgb(200, 64, 0), gray, BlendMode::PlusLighter);
        assert_eq!((plus.r, plus.g, plus.b), (255, 192, 128));

        // Semi-transparent PlusLighter over transparent must unpremultiply back to straight alpha.
        let semi = blend_mode_rgba(
            ColorRgba::rgba(200, 100, 50, 128),
            ColorRgba::TRANSPARENT,
            BlendMode::PlusLighter,
        );
        assert_eq!(semi.a, 128);
        assert!((semi.r as i16 - 200).abs() <= 1, "r={}", semi.r);
        assert!((semi.g as i16 - 100).abs() <= 1, "g={}", semi.g);
        assert!((semi.b as i16 - 50).abs() <= 1, "b={}", semi.b);

        // Semi-transparent PlusLighter over semi-transparent backdrop:
        // premul = (200*0.5 + 0*0.25) = 100, out_a = 0.75 -> straight r = 100/0.75 ~= 133.
        let semi_both = blend_mode_rgba(
            ColorRgba::rgba(200, 0, 0, 128),
            ColorRgba::rgba(0, 100, 0, 64),
            BlendMode::PlusLighter,
        );
        assert!((semi_both.a as i16 - 192).abs() <= 1, "a={}", semi_both.a);
        assert!((semi_both.r as i16 - 133).abs() <= 2, "r={}", semi_both.r);
        assert!((semi_both.g as i16 - 33).abs() <= 2, "g={}", semi_both.g);
    }
}
