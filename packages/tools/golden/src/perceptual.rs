//! Alpha-aware Kotsarenko & Ramos (2010) YIQ perceptual distance and Vyshniauskas (2009) 3×3
//! neighborhood anti-aliasing edge detector for [`crate::diff_rgba`].

use crate::image::{Rgba8, RgbaView};

/// Maximum squared YIQ color distance (Kotsarenko & Ramos 2010), used to normalize perceptual ΔE.
pub const MAX_YIQ_DELTA: f32 = 35_215.0;

#[inline(always)]
fn yiq_delta_sq_rgb(r1: f32, g1: f32, b1: f32, r2: f32, g2: f32, b2: f32) -> f32 {
    let dr = r1 - r2;
    let dg = g1 - g2;
    let db = b1 - b2;
    let dy = dr * 0.298_895_3 + dg * 0.586_622_5 + db * 0.114_482_23;
    let di = dr * 0.595_978 - dg * 0.274_176_1 - db * 0.321_801_9;
    let dq = dr * 0.211_470_17 - dg * 0.522_617_1 + db * 0.311_146_94;
    0.5053 * dy * dy + 0.299 * di * di + 0.1957 * dq * dq
}

/// Squared YIQ perceptual distance between two straight-alpha pixels. When either pixel is
/// non-opaque, evaluates over both black and white backdrops and takes the maximum so alpha-only
/// differences on any color never vanish.
#[inline]
pub(crate) fn yiq_delta_sq_rgba(p1: Rgba8, p2: Rgba8) -> f32 {
    let f = |v: u8| f32::from(v);
    if p1[3] == 255 && p2[3] == 255 {
        return yiq_delta_sq_rgb(f(p1[0]), f(p1[1]), f(p1[2]), f(p2[0]), f(p2[1]), f(p2[2]));
    }
    let a1 = f(p1[3]) * (1.0 / 255.0);
    let a2 = f(p2[3]) * (1.0 / 255.0);
    let over = |p: Rgba8, a: f32, backdrop: f32| {
        let inv = backdrop * (1.0 - a);
        (f(p[0]) * a + inv, f(p[1]) * a + inv, f(p[2]) * a + inv)
    };
    let delta = |backdrop: f32| {
        let (r1, g1, b1) = over(p1, a1, backdrop);
        let (r2, g2, b2) = over(p2, a2, backdrop);
        yiq_delta_sq_rgb(r1, g1, b1, r2, g2, b2)
    };
    delta(0.0).max(delta(255.0))
}

/// Signed YIQ luma difference used by the anti-aliasing detector, with non-opaque pixels blended
/// over white exactly like pixelmatch's `colorDelta(.., yOnly = true)`.
#[inline(always)]
fn signed_luma_delta(p1: Rgba8, p2: Rgba8) -> f32 {
    let luma = |p: Rgba8| {
        let a = f32::from(p[3]) * (1.0 / 255.0);
        (f32::from(p[0]) * 0.298_895_3 + f32::from(p[1]) * 0.586_622_5 + f32::from(p[2]) * 0.114_482_23)
            * a
            + 255.0 * (1.0 - a)
    };
    luma(p1) - luma(p2)
}

/// The clamped 3×3 neighborhood bounds of `(x, y)` and whether it touches the image edge.
#[inline(always)]
fn neighborhood(img: RgbaView<'_>, x: u32, y: u32) -> (u32, u32, u32, u32, usize) {
    let (x0, y0) = (x.saturating_sub(1), y.saturating_sub(1));
    let (x1, y1) = ((x + 1).min(img.width() - 1), (y + 1).min(img.height() - 1));
    (x0, y0, x1, y1, usize::from(x == x0 || x == x1 || y == y0 || y == y1))
}

#[inline]
fn has_many_siblings(img: RgbaView<'_>, x: u32, y: u32) -> bool {
    let (x0, y0, x1, y1, mut zeroes) = neighborhood(img, x, y);
    let center = img.pixel(x, y);
    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if (nx, ny) != (x, y) && img.pixel(nx, ny) == center {
                zeroes += 1;
                if zeroes > 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Vyshniauskas (2009) 3×3 anti-aliasing detector: `true` only when `(x, y)` sits on a 1px
/// contrasting fringe whose darkest or brightest neighbor belongs to a solid region shared by both
/// images.
pub(crate) fn is_antialiased(img1: RgbaView<'_>, img2: RgbaView<'_>, x: u32, y: u32) -> bool {
    let (x0, y0, x1, y1, mut zeroes) = neighborhood(img1, x, y);
    let center = img1.pixel(x, y);
    let (mut min_delta, mut max_delta) = (0.0f32, 0.0f32);
    let (mut min_at, mut max_at) = ((0u32, 0u32), (0u32, 0u32));
    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if (nx, ny) == (x, y) {
                continue;
            }
            let delta = signed_luma_delta(center, img1.pixel(nx, ny));
            if delta == 0.0 {
                zeroes += 1;
                if zeroes > 2 {
                    return false;
                }
            } else if delta < min_delta {
                min_delta = delta;
                min_at = (nx, ny);
            } else if delta > max_delta {
                max_delta = delta;
                max_at = (nx, ny);
            }
        }
    }
    if min_delta == 0.0 || max_delta == 0.0 {
        return false;
    }
    let solid_in_both = |(px, py): (u32, u32)| has_many_siblings(img1, px, py) && has_many_siblings(img2, px, py);
    solid_in_both(min_at) || solid_in_both(max_at)
}
