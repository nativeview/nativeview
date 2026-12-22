//! `const fn` OKLCH ⇄ sRGB conversion, premultiplied OKLab/sRGB color mixing, sRGB gamut
//! mapping, and WCAG 2.1 / APCA contrast math.
//!
//! All OKLCH/OKLab conversion and mixing math delegates to the single-source `const fn` core in
//! [`nativeview_abi::oklch`] so compile-time CSS evaluation (`nativeview-style-syntax`) and
//! runtime styling (`nativeview-style`, `nativeview-ui`) produce bit-identical quantized sRGBA
//! values with zero heap allocations.

use nativeview_abi::oklch::{
    decode_srgb_channel, mix_oklab_rgba, mix_srgb_rgba, oklch_to_srgb_rgba, powf, scale_alpha_rgba,
    srgb_to_oklch,
};
use nativeview_abi::ColorRgba;

pub use nativeview_abi::oklch::MAX_CHROMA;

/// A perceptual OKLCH color: lightness `l ∈ [0, 1]`, chroma `c ≥ 0`, hue `h` in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    /// Perceptual lightness (`0.0..=1.0`).
    pub l: f32,
    /// Chroma intensity (`>= 0.0`).
    pub c: f32,
    /// Hue angle in degrees (`0.0..360.0`).
    pub h: f32,
}

impl Oklch {
    /// Constructs a new OKLCH color from lightness, chroma, and hue in degrees.
    pub const fn new(l: f32, c: f32, h: f32) -> Self {
        Self { l, c, h }
    }

    /// Maps into the sRGB gamut by bisecting chroma (hue and lightness are preserved), then
    /// quantizes to 8-bit sRGB.
    pub const fn to_srgb(self) -> ColorRgba {
        oklch_to_srgb_rgba(self.l, self.c, self.h, 255)
    }

    /// Maps into the sRGB gamut and sets the alpha channel from a normalized `0.0..=1.0` factor.
    pub const fn to_srgb_alpha(self, alpha: f32) -> ColorRgba {
        scale_alpha(self.to_srgb(), alpha)
    }

    /// Converts an 8-bit sRGB color into OKLCH (alpha is ignored).
    pub const fn from_srgb(color: ColorRgba) -> Self {
        let [l, c, h] = srgb_to_oklch(color.r, color.g, color.b);
        Self { l, c, h }
    }
}

/// Replaces the alpha channel.
pub const fn with_alpha(color: ColorRgba, alpha: u8) -> ColorRgba {
    color.with_alpha(alpha)
}

/// Multiplies `color`'s existing alpha channel by `factor` (clamped to `0.0..=1.0`, non-finite → `0`).
pub const fn scale_alpha(color: ColorRgba, factor: f32) -> ColorRgba {
    scale_alpha_rgba(color, factor)
}

/// Premultiplied perceptual color mix in OKLab space, matching CSS Color 5
/// `color-mix(in oklab, a <ratio_a>, b <1 - ratio_a>)`.
///
/// `ratio_a` is clamped to `0.0..=1.0` (`NaN` falls back to `0.5`). Mixing against a transparent
/// color preserves the opaque color's chromaticity while scaling alpha by the opaque weight.
pub const fn mix_oklab(a: ColorRgba, b: ColorRgba, ratio_a: f32) -> ColorRgba {
    mix_oklab_rgba(a, b, ratio_a)
}

/// Premultiplied color mix in 8-bit sRGB space, matching CSS Color 5
/// `color-mix(in srgb, a <ratio_a>, b <1 - ratio_a>)`.
///
/// `ratio_a` is clamped to `0.0..=1.0` (`NaN` falls back to `0.5`).
pub const fn mix_srgb(a: ColorRgba, b: ColorRgba, ratio_a: f32) -> ColorRgba {
    mix_srgb_rgba(a, b, ratio_a)
}

/// Source-over composites `fg` onto an opaque `bg` in 8-bit sRGB space (browser semantics).
pub const fn composite(fg: ColorRgba, bg: ColorRgba) -> ColorRgba {
    const fn mix(f: u8, b: u8, a: u32) -> u8 {
        ((f as u32 * a + b as u32 * (255 - a) + 127) / 255) as u8
    }
    let a = fg.a as u32;
    ColorRgba::rgb(mix(fg.r, bg.r, a), mix(fg.g, bg.g, a), mix(fg.b, bg.b, a))
}

/// WCAG 2.1 relative luminance of an opaque sRGB color.
pub const fn relative_luminance(c: ColorRgba) -> f64 {
    0.2126 * decode_srgb_channel(c.r)
        + 0.7152 * decode_srgb_channel(c.g)
        + 0.0722 * decode_srgb_channel(c.b)
}

/// WCAG 2.1 contrast ratio (`1.0 ..= 21.0`) between two opaque colors.
pub const fn wcag_contrast(a: ColorRgba, b: ColorRgba) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// APCA (SAPC 0.0.98G-4g) lightness contrast `Lc` of `text` on `bg`; positive for dark-on-light,
/// negative for light-on-dark. Use `abs()` against the APCA readability thresholds.
pub const fn apca_contrast(text: ColorRgba, bg: ColorRgba) -> f64 {
    const fn screen_y(c: ColorRgba) -> f64 {
        const fn ch(v: u8) -> f64 {
            powf(v as f64 / 255.0, 2.4)
        }
        let y = 0.212_672_9 * ch(c.r) + 0.715_152_2 * ch(c.g) + 0.072_175 * ch(c.b);
        if y < 0.022 {
            y + powf(0.022 - y, 1.414)
        } else {
            y
        }
    }
    let (yt, yb) = (screen_y(text), screen_y(bg));
    let diff = yb - yt;
    if (if diff < 0.0 { -diff } else { diff }) < 0.000_5 {
        return 0.0;
    }
    let out = if yb > yt {
        let sapc = (powf(yb, 0.56) - powf(yt, 0.57)) * 1.14;
        if sapc < 0.1 {
            0.0
        } else {
            sapc - 0.027
        }
    } else {
        let sapc = (powf(yb, 0.65) - powf(yt, 0.62)) * 1.14;
        if sapc > -0.1 {
            0.0
        } else {
            sapc + 0.027
        }
    };
    out * 100.0
}

/// Picks whichever of `light` / `dark` foreground has the higher WCAG contrast on `fill`.
pub const fn best_foreground(fill: ColorRgba, light: ColorRgba, dark: ColorRgba) -> ColorRgba {
    if wcag_contrast(light, fill) >= wcag_contrast(dark, fill) {
        light
    } else {
        dark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_round_trips_known_tailwind_values() {
        assert_eq!(Oklch::new(0.141, 0.005, 285.823).to_srgb(), ColorRgba::rgb(0x09, 0x09, 0x0b));
        assert_eq!(Oklch::new(0.21, 0.006, 285.885).to_srgb(), ColorRgba::rgb(0x18, 0x18, 0x1b));
        for c in [
            ColorRgba::rgb(0x38, 0xbd, 0xf8),
            ColorRgba::rgb(0xa7, 0x8b, 0xfa),
            ColorRgba::rgb(0xdc, 0x26, 0x26),
            ColorRgba::WHITE,
            ColorRgba::BLACK,
        ] {
            assert_eq!(Oklch::from_srgb(c).to_srgb(), c);
        }
    }

    #[test]
    fn contrast_formulas_match_reference_values() {
        assert!((wcag_contrast(ColorRgba::BLACK, ColorRgba::WHITE) - 21.0).abs() < 1e-9);
        assert!((apca_contrast(ColorRgba::BLACK, ColorRgba::WHITE) - 106.04).abs() < 0.1);
        assert!((apca_contrast(ColorRgba::WHITE, ColorRgba::BLACK) + 107.88).abs() < 0.1);
        let grey = ColorRgba::rgb(0x88, 0x88, 0x88);
        assert!((apca_contrast(grey, ColorRgba::WHITE) - 63.06).abs() < 0.2);
        assert_eq!(
            composite(ColorRgba::rgba(255, 255, 255, 128), ColorRgba::BLACK),
            ColorRgba::rgb(128, 128, 128)
        );
    }
}
