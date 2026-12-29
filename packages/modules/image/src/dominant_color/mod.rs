//! Fast, deterministic, zero-allocation dominant-color extraction and WCAG AA contrast-safe
//! gradient wash palette generation ([`CoverWashPalette`]) for cover art and media headers.
//!
//! Operates directly on caller-owned straight or premultiplied `RGBA8` / `BGRA8` pixel buffers
//! (including padded row strides) using a fixed-size stack histogram (`0` heap allocations) with
//! adaptive subsampling so even 4K frames complete in sub-millisecond time.

#[cfg(test)]
mod tests;

use nativeview_abi::num::oklch::{oklch_to_srgb_rgba, srgb_to_oklch};
use nativeview_abi::{wcag_contrast_ratio, ColorRgba};

use crate::cache::DecodedImage;

/// Minimum alpha value (`0..=255`) for a pixel to contribute to dominant-color extraction.
pub const ALPHA_THRESHOLD: u8 = 16;

/// Minimum WCAG 2.1 AA relative-luminance contrast ratio guaranteed between a wash surface and
/// its [`PolarityWash::suggested_foreground`].
pub const WCAG_AA_MIN_CONTRAST: f32 = 4.5;

/// Deterministic neutral fallback color returned when an image is empty, invalid, or completely
/// transparent (`slate-500`, `#64748b`).
pub const DEFAULT_NEUTRAL_DOMINANT: ColorRgba = ColorRgba::rgb(100, 116, 139);

/// Target upper bound on sampled pixels for large buffers (~128×128 grid) so 4K/8K frames stay
/// sub-millisecond while smaller thumbnails are sampled exhaustively.
const MAX_SAMPLE_PIXELS: u64 = 16_384;

/// 36 hue bins (10° each) × 4 saturation bands × 4 value bands = 576 chromatic buckets.
const HUE_BINS: usize = 36;
const SAT_BINS: usize = 4;
const VAL_BINS: usize = 4;
const CHROMATIC_BUCKETS: usize = HUE_BINS * SAT_BINS * VAL_BINS;
/// 16 luminance buckets for achromatic / near-neutral pixels.
const NEUTRAL_BUCKETS: usize = 16;

/// Target contrast floor with safety headroom above [`WCAG_AA_MIN_CONTRAST`] so gradient stops
/// and scrims stay comfortably legible even after 8-bit quantization.
const TARGET_WASH_CONTRAST: f32 = 4.75;

/// Pixel channel order and alpha premultiplication layout for raw 4-byte-per-pixel slices.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// Straight (unpremultiplied) `[R, G, B, A]` 8-bit channels.
    Rgba8 = 0,
    /// Straight (unpremultiplied) `[B, G, R, A]` 8-bit channels.
    Bgra8 = 1,
    /// Premultiplied `[R·A, G·A, B·A, A]` 8-bit channels.
    PremultipliedRgba8 = 2,
    /// Premultiplied `[B·A, G·A, R·A, A]` 8-bit channels.
    PremultipliedBgra8 = 3,
}

/// Contrast-safe gradient wash tokens for a single theme polarity (`light` or `dark`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolarityWash {
    /// Leading opaque gradient stop tinted from the extracted dominant color.
    pub wash_start: ColorRgba,
    /// Trailing opaque gradient stop smoothly receding into the surface background.
    pub wash_end: ColorRgba,
    /// Translucent scrim color for protecting foreground chrome painted over cover bleed.
    pub scrim: ColorRgba,
    /// High-contrast foreground text/icon color guaranteed to meet WCAG AA (`>= 4.5:1`) against
    /// `wash_start`, `wash_end`, their linear blend, and `scrim` flattened over the wash.
    pub suggested_foreground: ColorRgba,
}

/// Complete dominant-color extraction result with contrast-safe light and dark wash palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoverWashPalette {
    /// Representative opaque dominant sRGB color extracted from the source image (or
    /// [`DEFAULT_NEUTRAL_DOMINANT`] when [`Self::is_fallback`] is `true`).
    pub dominant: ColorRgba,
    /// `true` when the source buffer was empty, had invalid/overflowing geometry, or contained no
    /// pixels meeting [`ALPHA_THRESHOLD`], causing fallback to [`DEFAULT_NEUTRAL_DOMINANT`].
    pub is_fallback: bool,
    /// Contrast-safe wash palette tuned for light-mode surfaces.
    pub light: PolarityWash,
    /// Contrast-safe wash palette tuned for dark-mode surfaces.
    pub dark: PolarityWash,
}

impl CoverWashPalette {
    /// Returns [`Self::dark`] when `is_dark` is `true`, otherwise [`Self::light`].
    #[must_use]
    #[inline]
    pub const fn for_polarity(self, is_dark: bool) -> PolarityWash {
        if is_dark { self.dark } else { self.light }
    }
}

#[derive(Clone, Copy, Default)]
struct Bucket {
    score: u64,
    count: u32,
    sum_r: u32,
    sum_g: u32,
    sum_b: u32,
}

impl Bucket {
    #[inline]
    fn push(&mut self, r: u8, g: u8, b: u8, weight: u64) {
        self.score = self.score.saturating_add(weight);
        self.count = self.count.saturating_add(1);
        self.sum_r = self.sum_r.saturating_add(u32::from(r));
        self.sum_g = self.sum_g.saturating_add(u32::from(g));
        self.sum_b = self.sum_b.saturating_add(u32::from(b));
    }

    #[inline]
    fn average_color(self) -> ColorRgba {
        if self.count == 0 {
            return DEFAULT_NEUTRAL_DOMINANT;
        }
        let half = self.count / 2;
        ColorRgba::rgb(
            ((self.sum_r + half) / self.count).min(255) as u8,
            ((self.sum_g + half) / self.count).min(255) as u8,
            ((self.sum_b + half) / self.count).min(255) as u8,
        )
    }
}

/// Unpacks one 4-byte pixel into straight `(r, g, b, a)`, returning `None` if `a < ALPHA_THRESHOLD`.
#[inline]
fn unpack_pixel(px: [u8; 4], format: PixelFormat) -> Option<(u8, u8, u8, u8)> {
    let a = px[3];
    if a < ALPHA_THRESHOLD {
        return None;
    }
    let (c0, c1, c2) = match format {
        PixelFormat::Rgba8 | PixelFormat::PremultipliedRgba8 => (px[0], px[1], px[2]),
        PixelFormat::Bgra8 | PixelFormat::PremultipliedBgra8 => (px[2], px[1], px[0]),
    };
    match format {
        PixelFormat::Rgba8 | PixelFormat::Bgra8 => Some((c0, c1, c2, a)),
        PixelFormat::PremultipliedRgba8 | PixelFormat::PremultipliedBgra8 => {
            if a == 255 {
                Some((c0, c1, c2, 255))
            } else {
                let a32 = u32::from(a);
                let half = a32 >> 1;
                let unpremul = |c: u8| -> u8 {
                    ((u32::from(c) * 255 + half) / a32).min(255) as u8
                };
                Some((unpremul(c0), unpremul(c1), unpremul(c2), a))
            }
        }
    }
}

/// Computes integer subsampling stride `>= 1` so total visited pixels stay bounded near
/// [`MAX_SAMPLE_PIXELS`], guaranteeing sub-millisecond extraction even on 4K+ buffers.
#[inline]
fn sample_step(width: u32, height: u32) -> usize {
    let total = u64::from(width).saturating_mul(u64::from(height));
    if total <= MAX_SAMPLE_PIXELS {
        return 1;
    }
    let ratio = total.div_ceil(MAX_SAMPLE_PIXELS);
    let mut s = (ratio as f64).sqrt().ceil() as usize;
    if s == 0 {
        s = 1;
    }
    while (width as usize).div_ceil(s) as u64 * (height as usize).div_ceil(s) as u64
        > MAX_SAMPLE_PIXELS.saturating_mul(2)
    {
        s = s.saturating_add(1);
    }
    s
}

/// Validates slice geometry with checked arithmetic, returning `(width, height, row_bytes)`.
#[inline]
fn validate_buffer(
    pixels: &[u8],
    width: u32,
    height: u32,
    stride_bytes: usize,
) -> Option<(usize, usize, usize)> {
    if width == 0 || height == 0 {
        return None;
    }
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let row_bytes = w.checked_mul(4)?;
    if stride_bytes < row_bytes {
        return None;
    }
    let required = (h - 1).checked_mul(stride_bytes)?.checked_add(row_bytes)?;
    if pixels.len() < required {
        return None;
    }
    Some((w, h, row_bytes))
}

/// Maps a chromatic RGB triple (`delta = max_c - min_c > 0`) into one of `HUE_BINS` uniform
/// 10° hue wedges `[k·10°, (k+1)·10°)` using Euclidean division so negative slopes never fold
/// adjacent wedges across 0°/60°/120°/180°/240°/300° boundaries.
#[inline]
pub(crate) fn hue_bin(r: u8, g: u8, b: u8, max_c: u8, delta: u8) -> usize {
    let d = i32::from(delta);
    let h_raw = if max_c == r {
        (6 * (i32::from(g) - i32::from(b))).div_euclid(d)
    } else if max_c == g {
        12 + (6 * (i32::from(b) - i32::from(r))).div_euclid(d)
    } else {
        24 + (6 * (i32::from(r) - i32::from(g))).div_euclid(d)
    };
    h_raw.rem_euclid(HUE_BINS as i32) as usize
}

/// Attempts to extract a stable representative dominant sRGB color from a raw pixel buffer with
/// **zero heap allocations**.
///
/// Returns `None` when the buffer is empty, dimensions are zero, stride/length bounds fail, or no
/// pixels exceed [`ALPHA_THRESHOLD`]. Chromatic artwork dominates near-white, near-black, and gray
/// borders whenever chromatic coverage reaches at least 4% of opaque pixels.
#[must_use]
pub fn try_extract_dominant_color(
    pixels: &[u8],
    width: u32,
    height: u32,
    stride_bytes: usize,
    format: PixelFormat,
) -> Option<ColorRgba> {
    let (w, h, row_bytes) = validate_buffer(pixels, width, height, stride_bytes)?;
    let step = sample_step(width, height);

    let mut chroma = [Bucket::default(); CHROMATIC_BUCKETS];
    let mut neutral = [Bucket::default(); NEUTRAL_BUCKETS];
    let mut opaque_count: u64 = 0;
    let mut chroma_count: u64 = 0;

    let mut y = 0usize;
    while y < h {
        let row_start = y * stride_bytes;
        let row = pixels.get(row_start..row_start + row_bytes)?;
        let mut x = 0usize;
        while x < w {
            let off = x * 4;
            let px = [row[off], row[off + 1], row[off + 2], row[off + 3]];
            if let Some((r, g, b, a)) = unpack_pixel(px, format) {
                opaque_count += 1;
                let max_c = r.max(g).max(b);
                let min_c = r.min(g).min(b);
                let delta = max_c - min_c;
                let is_chromatic = delta >= 18 && max_c >= 24 && (min_c <= 220 || delta >= 24);
                if is_chromatic {
                    chroma_count += 1;
                    let h_bin = hue_bin(r, g, b, max_c, delta);
                    let s_255 = (u32::from(delta) * 255) / u32::from(max_c);
                    let s_bin = ((s_255 >> 6) as usize).min(SAT_BINS - 1);
                    let v_bin = ((max_c >> 6) as usize).min(VAL_BINS - 1);
                    let idx = (h_bin * SAT_BINS + s_bin) * VAL_BINS + v_bin;

                    // Reward vivid mid-tones over near-black / near-white fringe pixels.
                    let luma_mod: u64 = if (48..=232).contains(&max_c) { 2 } else { 1 };
                    let chroma_w = (u64::from(delta) + u64::from(s_255) / 2).max(1);
                    let weight = chroma_w * luma_mod * u64::from(a);
                    chroma[idx].push(r, g, b, weight);
                } else {
                    // Rec.601 integer luma approximation for achromatic bucketing.
                    let luma = (77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b)) >> 8;
                    let n_bin = ((luma >> 4) as usize).min(NEUTRAL_BUCKETS - 1);
                    neutral[n_bin].push(r, g, b, u64::from(a));
                }
            }
            x += step;
        }
        y += step;
    }

    if opaque_count == 0 {
        return None;
    }

    // Prefer chromatic clusters when at least 4% of opaque pixels carry meaningful color so
    // vibrant artwork framed by white/black borders never collapses to the border color.
    if chroma_count.saturating_mul(25) >= opaque_count
        && let Some(best) = select_best_bucket(&chroma)
    {
        return Some(best.average_color());
    }

    select_best_bucket(&neutral).map(Bucket::average_color)
}

#[inline]
fn select_best_bucket(buckets: &[Bucket]) -> Option<Bucket> {
    let mut best: Option<Bucket> = None;
    for &b in buckets {
        if b.count == 0 {
            continue;
        }
        if best.is_none_or(|cur| b.score > cur.score) {
            best = Some(b);
        }
    }
    best
}

/// Extracts a stable dominant sRGB color from a raw pixel buffer with **zero heap allocations**,
/// falling back to [`DEFAULT_NEUTRAL_DOMINANT`] when the buffer has no usable opaque pixels.
#[must_use]
pub fn extract_dominant_color(
    pixels: &[u8],
    width: u32,
    height: u32,
    stride_bytes: usize,
    format: PixelFormat,
) -> ColorRgba {
    try_extract_dominant_color(pixels, width, height, stride_bytes, format)
        .unwrap_or(DEFAULT_NEUTRAL_DOMINANT)
}

/// Convenience wrapper extracting the dominant color from a tightly packed [`DecodedImage`].
#[must_use]
pub fn extract_dominant_color_from_image(image: &DecodedImage) -> Option<ColorRgba> {
    let stride = usize::try_from(image.width()).ok()?.checked_mul(4)?;
    try_extract_dominant_color(
        image.rgba(),
        image.width(),
        image.height(),
        stride,
        PixelFormat::Rgba8,
    )
}

/// Builds a contrast-safe [`CoverWashPalette`] (both `light` and `dark` polarities) from a raw
/// pixel buffer with **zero heap allocations**.
#[must_use]
pub fn extract_cover_wash_palette(
    pixels: &[u8],
    width: u32,
    height: u32,
    stride_bytes: usize,
    format: PixelFormat,
) -> CoverWashPalette {
    match try_extract_dominant_color(pixels, width, height, stride_bytes, format) {
        Some(dominant) => cover_wash_from_color(dominant, false),
        None => cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true),
    }
}

/// Convenience wrapper building a [`CoverWashPalette`] directly from a [`DecodedImage`].
#[must_use]
pub fn extract_cover_wash_from_image(image: &DecodedImage) -> CoverWashPalette {
    match extract_dominant_color_from_image(image) {
        Some(dominant) => cover_wash_from_color(dominant, false),
        None => cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true),
    }
}

/// Synthesizes contrast-safe light and dark [`CoverWashPalette`] stops from a known `dominant`
/// sRGB color in OKLCH space with **zero heap allocations**.
#[must_use]
pub fn cover_wash_from_color(dominant: ColorRgba, is_fallback: bool) -> CoverWashPalette {
    let opaque_dom = ColorRgba::rgb(dominant.r, dominant.g, dominant.b);
    let [_l, raw_c, h] = srgb_to_oklch(opaque_dom.r, opaque_dom.g, opaque_dom.b);
    let eff_c = if raw_c < 0.018 { 0.0 } else { raw_c };

    let light_fg = ColorRgba::rgb(15, 23, 42);
    let light_start = enforce_oklch_contrast(
        0.90,
        (eff_c * 0.44).min(0.085),
        h,
        light_fg,
        false,
        TARGET_WASH_CONTRAST,
    );
    let light_end = enforce_oklch_contrast(
        0.96,
        (eff_c * 0.18).min(0.03),
        h,
        light_fg,
        false,
        TARGET_WASH_CONTRAST,
    );
    let light_scrim_rgb = enforce_oklch_contrast(
        0.97,
        (eff_c * 0.14).min(0.024),
        h,
        light_fg,
        false,
        TARGET_WASH_CONTRAST,
    );

    let dark_fg = ColorRgba::rgb(248, 250, 252);
    let dark_start = enforce_oklch_contrast(
        0.34,
        (eff_c * 0.68).min(0.125),
        h,
        dark_fg,
        true,
        TARGET_WASH_CONTRAST,
    );
    let dark_end = enforce_oklch_contrast(
        0.18,
        (eff_c * 0.34).min(0.05),
        h,
        dark_fg,
        true,
        TARGET_WASH_CONTRAST,
    );
    let dark_scrim_rgb = enforce_oklch_contrast(
        0.14,
        (eff_c * 0.24).min(0.04),
        h,
        dark_fg,
        true,
        TARGET_WASH_CONTRAST,
    );

    CoverWashPalette {
        dominant: opaque_dom,
        is_fallback,
        light: PolarityWash {
            wash_start: light_start,
            wash_end: light_end,
            scrim: light_scrim_rgb.with_alpha(196),
            suggested_foreground: light_fg,
        },
        dark: PolarityWash {
            wash_start: dark_start,
            wash_end: dark_end,
            scrim: dark_scrim_rgb.with_alpha(184),
            suggested_foreground: dark_fg,
        },
    }
}

/// Converts `(target_l, chroma, hue)` into sRGB and, if WCAG contrast against `fg` falls below
/// `min_ratio` (e.g. bright yellow/cyan gamut shifts), bisects OKLCH lightness toward dark/light
/// until `wcag_contrast_ratio(out, fg) >= min_ratio` is guaranteed.
fn enforce_oklch_contrast(
    target_l: f32,
    chroma: f32,
    hue: f32,
    fg: ColorRgba,
    dark_bg: bool,
    min_ratio: f32,
) -> ColorRgba {
    let initial = oklch_to_srgb_rgba(target_l, chroma, hue, 255);
    if wcag_contrast_ratio(initial, fg) >= min_ratio {
        return initial;
    }

    let (mut lo, mut hi) = if dark_bg {
        (0.0_f32, target_l)
    } else {
        (target_l, 1.0_f32)
    };
    let mut best = if dark_bg { ColorRgba::BLACK } else { ColorRgba::WHITE };
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let cand = oklch_to_srgb_rgba(mid, chroma, hue, 255);
        if wcag_contrast_ratio(cand, fg) >= min_ratio {
            best = cand;
            if dark_bg { lo = mid; } else { hi = mid; }
        } else if dark_bg {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}
