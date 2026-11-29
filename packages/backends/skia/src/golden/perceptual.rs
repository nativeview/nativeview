//! Alpha-aware Kotsarenko & Ramos (2010) YIQ perceptual distance and Vyshniauskas (2009) 3×3
//! neighborhood anti-aliasing edge detector for [`super::diff_pixel_buffers`].

use crate::raster::PixelBuffer;

/// Maximum squared YIQ color distance (Kotsarenko & Ramos 2010), used to normalize perceptual ΔE.
pub const MAX_YIQ_DELTA: f32 = 35_215.0;

#[inline(always)]
fn read_rgba(pixels: &[u32], alpha: Option<&[u8]>, idx: usize) -> (u8, u8, u8, u8) {
    let px = pixels[idx];
    let (r, g, b) = PixelBuffer::unpack_rgb(px);
    let a = alpha.map_or(255, |al| al[idx]);
    (r, g, b, a)
}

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

/// Computes squared Kotsarenko & Ramos (2010) YIQ perceptual distance between two straight-alpha
/// RGBA pixels. When either pixel is non-opaque, evaluates over both black (`0`) and white (`255`)
/// backdrops and takes the maximum so alpha-only differences on any color never vanish.
#[inline]
pub(crate) fn yiq_delta_sq_rgba(p1: (u8, u8, u8, u8), p2: (u8, u8, u8, u8)) -> f32 {
    if p1.3 == 255 && p2.3 == 255 {
        return yiq_delta_sq_rgb(
            f32::from(p1.0),
            f32::from(p1.1),
            f32::from(p1.2),
            f32::from(p2.0),
            f32::from(p2.1),
            f32::from(p2.2),
        );
    }
    let a1 = f32::from(p1.3) * (1.0 / 255.0);
    let a2 = f32::from(p2.3) * (1.0 / 255.0);
    let d_black = yiq_delta_sq_rgb(
        f32::from(p1.0) * a1,
        f32::from(p1.1) * a1,
        f32::from(p1.2) * a1,
        f32::from(p2.0) * a2,
        f32::from(p2.1) * a2,
        f32::from(p2.2) * a2,
    );
    let inv1 = 255.0 * (1.0 - a1);
    let inv2 = 255.0 * (1.0 - a2);
    let d_white = yiq_delta_sq_rgb(
        f32::from(p1.0) * a1 + inv1,
        f32::from(p1.1) * a1 + inv1,
        f32::from(p1.2) * a1 + inv1,
        f32::from(p2.0) * a2 + inv2,
        f32::from(p2.1) * a2 + inv2,
        f32::from(p2.2) * a2 + inv2,
    );
    d_black.max(d_white)
}

/// Signed YIQ luma difference used by the anti-aliasing detector, with non-opaque pixels blended
/// over white exactly like pixelmatch's `colorDelta(.., yOnly = true)`.
#[inline(always)]
fn signed_luma_delta(p1: (u8, u8, u8, u8), p2: (u8, u8, u8, u8)) -> f32 {
    let a1 = f32::from(p1.3) * (1.0 / 255.0);
    let a2 = f32::from(p2.3) * (1.0 / 255.0);
    let y1 = (f32::from(p1.0) * 0.298_895_3
        + f32::from(p1.1) * 0.586_622_5
        + f32::from(p1.2) * 0.114_482_23)
        * a1
        + 255.0 * (1.0 - a1);
    let y2 = (f32::from(p2.0) * 0.298_895_3
        + f32::from(p2.1) * 0.586_622_5
        + f32::from(p2.2) * 0.114_482_23)
        * a2
        + 255.0 * (1.0 - a2);
    y1 - y2
}

#[inline]
fn has_many_siblings(
    pixels: &[u32],
    alpha: Option<&[u8]>,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> bool {
    let x0 = x.saturating_sub(1);
    let y0 = y.saturating_sub(1);
    let x1 = (x + 1).min(width - 1);
    let y1 = (y + 1).min(height - 1);
    let w = width as usize;
    let center_idx = (y as usize) * w + (x as usize);
    let center_rgb = pixels[center_idx];
    let center_a = alpha.map_or(255, |al| al[center_idx]);
    let mut zeroes = usize::from(x == x0 || x == x1 || y == y0 || y == y1);

    for ny in y0..=y1 {
        let row = (ny as usize) * w;
        for nx in x0..=x1 {
            if nx == x && ny == y {
                continue;
            }
            let nidx = row + (nx as usize);
            if pixels[nidx] == center_rgb && alpha.map_or(255, |al| al[nidx]) == center_a {
                zeroes += 1;
                if zeroes > 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Vyshniauskas (2009) 3×3 neighborhood anti-aliasing detector: returns `true` only when `(x, y)`
/// sits on a 1px contrasting fringe whose darkest or brightest neighbor belongs to a solid region
/// shared by both `img1` and `img2`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn is_antialiased(
    img1_px: &[u32],
    img1_a: Option<&[u8]>,
    img2_px: &[u32],
    img2_a: Option<&[u8]>,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> bool {
    let x0 = x.saturating_sub(1);
    let y0 = y.saturating_sub(1);
    let x1 = (x + 1).min(width - 1);
    let y1 = (y + 1).min(height - 1);
    let w = width as usize;
    let center_idx = (y as usize) * w + (x as usize);
    let center = read_rgba(img1_px, img1_a, center_idx);

    let mut zeroes = usize::from(x == x0 || x == x1 || y == y0 || y == y1);
    let mut min_delta = 0.0f32;
    let mut max_delta = 0.0f32;
    let mut min_x = 0u32;
    let mut min_y = 0u32;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for ny in y0..=y1 {
        let row = (ny as usize) * w;
        for nx in x0..=x1 {
            if nx == x && ny == y {
                continue;
            }
            let neighbor = read_rgba(img1_px, img1_a, row + (nx as usize));
            let delta = signed_luma_delta(center, neighbor);
            if delta == 0.0 {
                zeroes += 1;
                if zeroes > 2 {
                    return false;
                }
            } else if delta < min_delta {
                min_delta = delta;
                min_x = nx;
                min_y = ny;
            } else if delta > max_delta {
                max_delta = delta;
                max_x = nx;
                max_y = ny;
            }
        }
    }

    if min_delta == 0.0 || max_delta == 0.0 {
        return false;
    }

    (has_many_siblings(img1_px, img1_a, min_x, min_y, width, height)
        && has_many_siblings(img2_px, img2_a, min_x, min_y, width, height))
        || (has_many_siblings(img1_px, img1_a, max_x, max_y, width, height)
            && has_many_siblings(img2_px, img2_a, max_x, max_y, width, height))
}
