//! Zero-allocation RGBA comparison engine: strict L∞, Kotsarenko & Ramos (2010) perceptual YIQ ΔE
//! (alpha-aware over black + white backdrops), Vyshniauskas (2009) 3×3 anti-aliasing edge
//! detection, and [`MaskRegion`] dynamic-region exclusion.

use crate::config::{GoldenDiffConfig, GoldenDiffError, GoldenDiffMode, GoldenDiffReport, MaskRegion};
use crate::image::{Rgba8, RgbaImage, RgbaView};
use crate::perceptual::{MAX_YIQ_DELTA, is_antialiased, yiq_delta_sq_rgba};

const MASKED: Rgba8 = [34, 211, 238, 255];
const AA_IGNORED: Rgba8 = [250, 204, 21, 255];
const MISMATCH: Rgba8 = [255, 32, 64, 255];

#[inline(always)]
fn dim_grayscale(p: Rgba8) -> Rgba8 {
    let luma = ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8;
    let dimmed = (luma >> 2).saturating_add(16);
    [dimmed, dimmed, dimmed, 255]
}

/// How one evaluated pixel compares.
enum Verdict {
    Match,
    AaIgnored,
    Mismatch,
}

/// Per-comparison constants hoisted out of the pixel loop.
struct Tolerance {
    yiq: bool,
    ignore_aa: bool,
    max_channel: u8,
    yiq_sq: f32,
}

/// Compares `expected` and `actual` under `config`, optionally painting a diagnostic diff image
/// into `diff_out` (dimmed grayscale reference, cyan masked regions, yellow AA-ignored fringes,
/// bright red mismatches).
///
/// Performs **0 heap allocations** when `diff_out` is `None` or already `width x height`.
pub fn diff_rgba(
    expected: RgbaView<'_>,
    actual: RgbaView<'_>,
    config: &GoldenDiffConfig,
    mut diff_out: Option<&mut RgbaImage>,
) -> Result<GoldenDiffReport, GoldenDiffError> {
    let (w, h) = (expected.width(), expected.height());
    if (w, h) != (actual.width(), actual.height()) {
        return Err(GoldenDiffError::DimensionMismatch { expected: (w, h), actual: (actual.width(), actual.height()) });
    }
    if let Some(buf) = diff_out.as_deref_mut() {
        buf.reshape(w, h);
    }
    let yiq = config.mode == GoldenDiffMode::YiqAntiAliased;
    let yiq_threshold = config.yiq_threshold.clamp(0.0, 1.0);
    let tol = Tolerance {
        yiq,
        ignore_aa: yiq && config.ignore_aa_edges,
        max_channel: config.max_channel_delta,
        yiq_sq: MAX_YIQ_DELTA * yiq_threshold * yiq_threshold,
    };
    let masks = config.masks.as_slice();
    let total_pixels = (w as usize).saturating_mul(h as usize);
    let (mut masked, mut mismatched, mut aa_ignored) = (0usize, 0usize, 0usize);
    let (mut max_channel_seen, mut max_yiq_sq_seen) = (0u8, 0.0f32);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0u32, 0u32);

    for y in 0..h {
        let row_has_mask = masks.iter().any(|m| m.contains_y(y));
        let in_mask = |x: u32| row_has_mask && masks.iter().any(|m| m.contains(x, y));
        // Row fast path: bit-identical rows cannot mismatch, so without a diff image only their
        // masked-pixel count matters.
        if diff_out.is_none() && expected.row(y) == actual.row(y) {
            if row_has_mask {
                masked += (0..w).filter(|&x| in_mask(x)).count();
            }
            continue;
        }
        for x in 0..w {
            let idx = (y as usize) * (w as usize) + x as usize;
            let paint = |out: &mut Option<&mut RgbaImage>, px: Rgba8| {
                if let Some(buf) = out.as_deref_mut() {
                    buf.put(idx, px);
                }
            };
            if in_mask(x) {
                masked += 1;
                paint(&mut diff_out, MASKED);
                continue;
            }
            let (e, a) = (expected.pixel(x, y), actual.pixel(x, y));
            let verdict = if e == a {
                Verdict::Match
            } else {
                let channel = (0..4).map(|c| e[c].abs_diff(a[c])).max().unwrap_or(0);
                max_channel_seen = max_channel_seen.max(channel);
                if channel <= tol.max_channel {
                    Verdict::Match
                } else if tol.yiq {
                    let d_sq = yiq_delta_sq_rgba(e, a);
                    max_yiq_sq_seen = max_yiq_sq_seen.max(d_sq);
                    if d_sq <= tol.yiq_sq {
                        Verdict::Match
                    } else if tol.ignore_aa
                        && (is_antialiased(expected, actual, x, y) || is_antialiased(actual, expected, x, y))
                    {
                        Verdict::AaIgnored
                    } else {
                        Verdict::Mismatch
                    }
                } else {
                    Verdict::Mismatch
                }
            };
            match verdict {
                Verdict::Match => paint(&mut diff_out, dim_grayscale(e)),
                Verdict::AaIgnored => {
                    aa_ignored += 1;
                    paint(&mut diff_out, AA_IGNORED);
                }
                Verdict::Mismatch => {
                    mismatched += 1;
                    (min_x, min_y, max_x, max_y) = (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y));
                    paint(&mut diff_out, MISMATCH);
                }
            }
        }
    }

    let evaluated_pixels = total_pixels.saturating_sub(masked);
    let mismatch_ratio = if evaluated_pixels == 0 { 0.0 } else { mismatched as f32 / evaluated_pixels as f32 };
    let ratio_budget = (evaluated_pixels as f64 * f64::from(config.max_mismatch_ratio.clamp(0.0, 1.0))) as usize;
    Ok(GoldenDiffReport {
        width: w,
        height: h,
        total_pixels,
        masked_pixels: masked,
        evaluated_pixels,
        mismatched_pixels: mismatched,
        aa_ignored_pixels: aa_ignored,
        max_channel_delta_seen: max_channel_seen,
        max_yiq_delta_seen: (max_yiq_sq_seen / MAX_YIQ_DELTA).sqrt(),
        mismatch_ratio,
        passed: mismatched <= config.max_mismatch_pixels.max(ratio_budget),
        diff_bbox: (mismatched > 0).then(|| MaskRegion::new(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)),
    })
}
