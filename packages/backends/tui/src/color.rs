//! Terminal color depth detection, RGBA alpha compositing, and RGB -> xterm-256 / ANSI-16
//! palette quantization.

use nativeview_abi::contains_ignore_ascii_case;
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

/// Precomputed sRGB-to-linear luminance lookup table for `0..=255` (WCAG 2.1 / IEC 61966-2-1),
/// eliminating `f32::powf(2.4)` calls from hot contrast checks.
const SRGB_LUM_LUT: [f32; 256] = [
    0.0, 3.03527e-4, 6.07054e-4, 9.10581e-4,
    1.214108e-3, 1.517635e-3, 1.821162e-3, 2.1246888e-3,
    2.428216e-3, 2.7317428e-3, 3.03527e-3, 3.3465358e-3,
    3.6765074e-3, 4.024717e-3, 4.391442e-3, 4.7769533e-3,
    5.1815165e-3, 5.6053917e-3, 6.048833e-3, 6.5120906e-3,
    6.99541e-3, 7.499032e-3, 8.023193e-3, 8.568126e-3,
    9.134059e-3, 9.721218e-3, 1.0329823e-2, 1.0960094e-2,
    1.1612245e-2, 1.2286488e-2, 1.29830325e-2, 1.3702083e-2,
    1.4443844e-2, 1.5208514e-2, 1.5996294e-2, 1.6807375e-2,
    1.7641954e-2, 1.850022e-2, 1.9382361e-2, 2.0288562e-2,
    2.121901e-2, 2.2173885e-2, 2.3153367e-2, 2.4157632e-2,
    2.518686e-2, 2.6241222e-2, 2.7320892e-2, 2.842604e-2,
    2.9556835e-2, 3.0713445e-2, 3.1896032e-2, 3.3104766e-2,
    3.4339808e-2, 3.5601314e-2, 3.688945e-2, 3.8204372e-2,
    3.9546236e-2, 4.09152e-2, 4.231141e-2, 4.373503e-2,
    4.5186203e-2, 4.6665087e-2, 4.8171826e-2, 4.9706567e-2,
    5.1269457e-2, 5.2860647e-2, 5.4480277e-2, 5.612849e-2,
    5.780543e-2, 5.9511237e-2, 6.1246052e-2, 6.3010015e-2,
    6.4803265e-2, 6.662594e-2, 6.847817e-2, 7.0360094e-2,
    7.227185e-2, 7.421357e-2, 7.618538e-2, 7.818742e-2,
    8.021982e-2, 8.228271e-2, 8.437621e-2, 8.650046e-2,
    8.865558e-2, 9.084171e-2, 9.3058966e-2, 9.530747e-2,
    9.758735e-2, 9.9898726e-2, 1.0224173e-1, 1.04616486e-1,
    1.07023105e-1, 1.0946171e-1, 1.1193243e-1, 1.14435375e-1,
    1.16970666e-1, 1.1953843e-1, 1.2213877e-1, 1.2477182e-1,
    1.2743768e-1, 1.3013647e-1, 1.3286832e-1, 1.3563333e-1,
    1.3843161e-1, 1.4126329e-1, 1.4412847e-1, 1.4702727e-1,
    1.4995979e-1, 1.5292615e-1, 1.5592647e-1, 1.5896083e-1,
    1.6202937e-1, 1.651322e-1, 1.682694e-1, 1.7144111e-1,
    1.746474e-1, 1.7788842e-1, 1.8116425e-1, 1.8447499e-1,
    1.8782078e-1, 1.9120169e-1, 1.9461782e-1, 1.9806932e-1,
    2.0155625e-1, 2.0507874e-1, 2.0863687e-1, 2.1223076e-1,
    2.158605e-1, 2.195262e-1, 2.2322796e-1, 2.2696587e-1,
    2.3074006e-1, 2.3455058e-1, 2.3839757e-1, 2.4228112e-1,
    2.4620132e-1, 2.5015828e-1, 2.541521e-1, 2.5818285e-1,
    2.6225066e-1, 2.663556e-1, 2.704978e-1, 2.746773e-1,
    2.7889428e-1, 2.8314874e-1, 2.8744084e-1, 2.9177064e-1,
    2.9613826e-1, 3.0054379e-1, 3.049873e-1, 3.0946892e-1,
    3.1398872e-1, 3.1854677e-1, 3.231432e-1, 3.277781e-1,
    3.3245152e-1, 3.3716363e-1, 3.4191442e-1, 3.4670407e-1,
    3.515326e-1, 3.5640013e-1, 3.613068e-1, 3.662526e-1,
    3.7123767e-1, 3.7626213e-1, 3.8132602e-1, 3.8642943e-1,
    3.9157248e-1, 3.9675522e-1, 4.0197778e-1, 4.072402e-1,
    4.125426e-1, 4.1788507e-1, 4.2326766e-1, 4.286905e-1,
    4.3415365e-1, 4.3965718e-1, 4.452012e-1, 4.507858e-1,
    4.5641103e-1, 4.62077e-1, 4.677838e-1, 4.7353148e-1,
    4.7932017e-1, 4.8514995e-1, 4.9102086e-1, 4.9693298e-1,
    5.028865e-1, 5.0888133e-1, 5.149177e-1, 5.2099556e-1,
    5.271151e-1, 5.332764e-1, 5.394795e-1, 5.4572445e-1,
    5.5201143e-1, 5.583404e-1, 5.647115e-1, 5.7112485e-1,
    5.7758045e-1, 5.8407843e-1, 5.9061885e-1, 5.9720176e-1,
    6.0382736e-1, 6.1049557e-1, 6.172066e-1, 6.239604e-1,
    6.3075715e-1, 6.3759685e-1, 6.444797e-1, 6.5140563e-1,
    6.5837485e-1, 6.653873e-1, 6.7244315e-1, 6.795425e-1,
    6.866853e-1, 6.9387174e-1, 7.011019e-1, 7.0837575e-1,
    7.156935e-1, 7.230551e-1, 7.3046076e-1, 7.379104e-1,
    7.454042e-1, 7.529422e-1, 7.605245e-1, 7.6815116e-1,
    7.758222e-1, 7.835378e-1, 7.912979e-1, 7.991027e-1,
    8.0695224e-1, 8.148466e-1, 8.2278574e-1, 8.307699e-1,
    8.38799e-1, 8.468732e-1, 8.549926e-1, 8.631572e-1,
    8.713671e-1, 8.796224e-1, 8.879231e-1, 8.962694e-1,
    9.046612e-1, 9.1309863e-1, 9.2158186e-1, 9.301109e-1,
    9.386857e-1, 9.473065e-1, 9.559733e-1, 9.646863e-1,
    9.734453e-1, 9.822506e-1, 9.911021e-1, 1.0,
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
