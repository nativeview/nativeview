//! Terminal color depth detection, RGBA alpha compositing, and RGB -> xterm-256 / ANSI-16
//! palette quantization.

use nativeview_abi::ColorRgba;
use nativeview_store::Rgba;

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
            && (contains_ascii_ci(&ct, "truecolor") || contains_ascii_ci(&ct, "24bit"))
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
            if contains_ascii_ci(&term, "direct")
                || contains_ascii_ci(&term, "truecolor")
                || contains_ascii_ci(&term, "kitty")
                || contains_ascii_ci(&term, "ghostty")
                || contains_ascii_ci(&term, "wezterm")
                || contains_ascii_ci(&term, "alacritty")
            {
                return Self::TrueColor;
            }
            if contains_ascii_ci(&term, "256color") {
                return Self::Ansi256;
            }
            return Self::Ansi16;
        }
        Self::Ansi16
    }
}

#[inline]
pub(crate) fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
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

/// Precomputed sRGB-to-linear luminance lookup table for `0..=255` (WCAG 2.1 / IEC 61966-2-1),
/// eliminating `f32::powf(2.4)` calls from hot contrast checks.
const SRGB_LUM_LUT: [f32; 256] = [
    0.00000000e+00, 3.03526984e-04, 6.07053967e-04, 9.10580951e-04,
    1.21410793e-03, 1.51763492e-03, 1.82116190e-03, 2.12468888e-03,
    2.42821587e-03, 2.73174285e-03, 3.03526984e-03, 3.34653576e-03,
    3.67650732e-03, 4.02471702e-03, 4.39144204e-03, 4.77695348e-03,
    5.18151670e-03, 5.60539162e-03, 6.04883302e-03, 6.51209079e-03,
    6.99541019e-03, 7.49903204e-03, 8.02319299e-03, 8.56812562e-03,
    9.13405870e-03, 9.72121732e-03, 1.03298230e-02, 1.09600940e-02,
    1.16122452e-02, 1.22864884e-02, 1.29830323e-02, 1.37020830e-02,
    1.44438436e-02, 1.52085144e-02, 1.59962934e-02, 1.68073758e-02,
    1.76419545e-02, 1.85002201e-02, 1.93823610e-02, 2.02885631e-02,
    2.12190104e-02, 2.21738848e-02, 2.31533662e-02, 2.41576324e-02,
    2.51868596e-02, 2.62412219e-02, 2.73208916e-02, 2.84260395e-02,
    2.95568344e-02, 3.07134437e-02, 3.18960331e-02, 3.31047666e-02,
    3.43398068e-02, 3.56013149e-02, 3.68894504e-02, 3.82043716e-02,
    3.95462353e-02, 4.09151969e-02, 4.23114106e-02, 4.37350293e-02,
    4.51862044e-02, 4.66650863e-02, 4.81718242e-02, 4.97065660e-02,
    5.12694584e-02, 5.28606470e-02, 5.44802764e-02, 5.61284900e-02,
    5.78054302e-02, 5.95112382e-02, 6.12460542e-02, 6.30100177e-02,
    6.48032667e-02, 6.66259386e-02, 6.84781698e-02, 7.03600957e-02,
    7.22718507e-02, 7.42135684e-02, 7.61853815e-02, 7.81874218e-02,
    8.02198203e-02, 8.22827071e-02, 8.43762115e-02, 8.65004620e-02,
    8.86555863e-02, 9.08417112e-02, 9.30589628e-02, 9.53074666e-02,
    9.75873471e-02, 9.98987282e-02, 1.02241733e-01, 1.04616484e-01,
    1.07023103e-01, 1.09461711e-01, 1.11932428e-01, 1.14435374e-01,
    1.16970668e-01, 1.19538428e-01, 1.22138772e-01, 1.24771818e-01,
    1.27437680e-01, 1.30136477e-01, 1.32868322e-01, 1.35633330e-01,
    1.38431615e-01, 1.41263291e-01, 1.44128471e-01, 1.47027266e-01,
    1.49959790e-01, 1.52926152e-01, 1.55926464e-01, 1.58960835e-01,
    1.62029376e-01, 1.65132195e-01, 1.68269400e-01, 1.71441101e-01,
    1.74647404e-01, 1.77888416e-01, 1.81164244e-01, 1.84474995e-01,
    1.87820772e-01, 1.91201683e-01, 1.94617830e-01, 1.98069320e-01,
    2.01556254e-01, 2.05078736e-01, 2.08636870e-01, 2.12230757e-01,
    2.15860500e-01, 2.19526200e-01, 2.23227957e-01, 2.26965874e-01,
    2.30740049e-01, 2.34550582e-01, 2.38397574e-01, 2.42281122e-01,
    2.46201327e-01, 2.50158285e-01, 2.54152094e-01, 2.58182853e-01,
    2.62250658e-01, 2.66355605e-01, 2.70497791e-01, 2.74677312e-01,
    2.78894263e-01, 2.83148740e-01, 2.87440838e-01, 2.91770650e-01,
    2.96138271e-01, 3.00543794e-01, 3.04987314e-01, 3.09468923e-01,
    3.13988713e-01, 3.18546778e-01, 3.23143209e-01, 3.27778098e-01,
    3.32451536e-01, 3.37163615e-01, 3.41914425e-01, 3.46704056e-01,
    3.51532600e-01, 3.56400144e-01, 3.61306780e-01, 3.66252596e-01,
    3.71237680e-01, 3.76262123e-01, 3.81326011e-01, 3.86429434e-01,
    3.91572478e-01, 3.96755231e-01, 4.01977780e-01, 4.07240212e-01,
    4.12542613e-01, 4.17885071e-01, 4.23267670e-01, 4.28690497e-01,
    4.34153636e-01, 4.39657174e-01, 4.45201195e-01, 4.50785783e-01,
    4.56411023e-01, 4.62077000e-01, 4.67783796e-01, 4.73531496e-01,
    4.79320183e-01, 4.85149940e-01, 4.91020850e-01, 4.96932995e-01,
    5.02886458e-01, 5.08881321e-01, 5.14917665e-01, 5.20995573e-01,
    5.27115126e-01, 5.33276404e-01, 5.39479489e-01, 5.45724461e-01,
    5.52011402e-01, 5.58340390e-01, 5.64711506e-01, 5.71124829e-01,
    5.77580440e-01, 5.84078418e-01, 5.90618841e-01, 5.97201788e-01,
    6.03827339e-01, 6.10495571e-01, 6.17206562e-01, 6.23960392e-01,
    6.30757136e-01, 6.37596874e-01, 6.44479682e-01, 6.51405637e-01,
    6.58374817e-01, 6.65387298e-01, 6.72443157e-01, 6.79542470e-01,
    6.86685312e-01, 6.93871761e-01, 7.01101892e-01, 7.08375780e-01,
    7.15693501e-01, 7.23055129e-01, 7.30460740e-01, 7.37910409e-01,
    7.45404210e-01, 7.52942217e-01, 7.60524505e-01, 7.68151147e-01,
    7.75822218e-01, 7.83537792e-01, 7.91297940e-01, 7.99102738e-01,
    8.06952258e-01, 8.14846572e-01, 8.22785754e-01, 8.30769877e-01,
    8.38799012e-01, 8.46873232e-01, 8.54992608e-01, 8.63157213e-01,
    8.71367119e-01, 8.79622397e-01, 8.87923118e-01, 8.96269353e-01,
    9.04661174e-01, 9.13098652e-01, 9.21581856e-01, 9.30110858e-01,
    9.38685728e-01, 9.47306537e-01, 9.55973353e-01, 9.64686248e-01,
    9.73445290e-01, 9.82250550e-01, 9.91102097e-01, 1.00000000e+00,
];

#[inline]
const fn srgb_channel_lum(c: u8) -> f32 {
    SRGB_LUM_LUT[c as usize]
}

/// Relative luminance in `[0.0, 1.0]` per WCAG 2.1.
#[inline]
pub const fn relative_luminance(c: ColorRgba) -> f32 {
    0.2126 * srgb_channel_lum(c.r)
        + 0.7152 * srgb_channel_lum(c.g)
        + 0.0722 * srgb_channel_lum(c.b)
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
#[inline]
pub fn contrast_ratio(a: ColorRgba, b: ColorRgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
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

        for c in 0u8..=255 {
            let v = f32::from(c) / 255.0;
            let expected = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            assert!(
                (srgb_channel_lum(c) - expected).abs() < 1e-6,
                "SRGB_LUM_LUT[{c}] mismatch"
            );
        }
    }
}
