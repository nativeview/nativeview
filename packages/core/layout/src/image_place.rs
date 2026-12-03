//! Quantized decode-bucket selection and aspect-preserving `ImageFit` placement math for the Skia
//! renderer.

use nve_engine::LayoutRect;
use nve_tables::tables::{ImageFit, ImageSampling};

use nve_abi::image::{IMAGE_DECODE_BUCKETS, SMALL_ICON_NATURAL_THRESHOLD_PX};

/// Source-to-destination mapping produced by [`compute_image_placement`] /
/// [`compute_image_placement_scaled`] for a given [`ImageFit`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageDrawPlacement {
    pub src_x: f32,
    pub src_y: f32,
    pub src_w: f32,
    pub src_h: f32,
    pub dst_x: f32,
    pub dst_y: f32,
    pub dst_w: f32,
    pub dst_h: f32,
}

/// Largest decode bucket `<= bucket` (`0` = natural size) whose scaled RGBA buffer fits
/// `max_bytes`, so a source is never decoded into a buffer the cache must reject (which would
/// otherwise repaint, miss, and re-decode forever). Falls back to the smallest bucket.
pub fn clamp_decode_bucket_to_budget(nat_w: u32, nat_h: u32, bucket: u16, max_bytes: usize) -> u16 {
    let fits = |b: u16| {
        let (w, h) = compute_scaled_dimensions(nat_w, nat_h, u32::from(b));
        (w as usize).saturating_mul(h as usize).saturating_mul(4) <= max_bytes
    };
    if fits(bucket) {
        return bucket;
    }
    let nat_max = nat_w.max(nat_h);
    IMAGE_DECODE_BUCKETS
        .iter()
        .rev()
        .copied()
        .filter(|&b| (bucket == 0 || b < bucket) && u32::from(b) < nat_max)
        .find(|&b| fits(b))
        .unwrap_or(IMAGE_DECODE_BUCKETS[0])
}

/// Snaps `max_edge_px` up to the smallest half-octave bucket in [`IMAGE_DECODE_BUCKETS`], or `0`
/// (natural/uncapped) when `max_edge_px > 4096`.
#[inline]
pub const fn quantize_decode_bucket(max_edge_px: u32) -> u16 {
    if max_edge_px == 0 {
        return IMAGE_DECODE_BUCKETS[0];
    }
    let mut i = 0;
    while i < IMAGE_DECODE_BUCKETS.len() {
        let b = IMAGE_DECODE_BUCKETS[i];
        if (b as u32) >= max_edge_px {
            return b;
        }
        i += 1;
    }
    0
}

/// Maps a quantized bucket (`0` or an entry of [`IMAGE_DECODE_BUCKETS`]) to its bit index `0..=13`.
#[inline]
pub const fn bucket_bit_index(bucket_px: u16) -> u32 {
    if bucket_px == 0 {
        return 0;
    }
    let mut i = 0;
    while i < IMAGE_DECODE_BUCKETS.len() {
        if IMAGE_DECODE_BUCKETS[i] == bucket_px {
            return (i + 1) as u32;
        }
        i += 1;
    }
    0
}

/// Maps bit index `0..=13` back to its bucket value (`0` = natural).
#[inline]
pub const fn bucket_from_bit_index(bit: u32) -> u16 {
    if bit == 0 || (bit as usize) > IMAGE_DECODE_BUCKETS.len() {
        0
    } else {
        IMAGE_DECODE_BUCKETS[(bit - 1) as usize]
    }
}

/// Computes the quantized max-edge bucket (`0` = natural size) required to draw a `(nat_w, nat_h)`
/// image into physical destination box `(dst_w_px, dst_h_px)` under `fit`.
#[inline]
pub fn compute_decode_bucket(
    nat_w: u32,
    nat_h: u32,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
) -> u16 {
    if nat_w == 0
        || nat_h == 0
        || !dst_w_px.is_finite()
        || !dst_h_px.is_finite()
        || dst_w_px <= 0.0
        || dst_h_px <= 0.0
    {
        return 0;
    }
    let nat_max = nat_w.max(nat_h);
    if nat_max <= SMALL_ICON_NATURAL_THRESHOLD_PX {
        return 0;
    }
    let nw = nat_w as f32;
    let nh = nat_h as f32;
    let scale = match fit {
        ImageFit::None => 1.0,
        ImageFit::Cover | ImageFit::Fill => (dst_w_px / nw).max(dst_h_px / nh).min(1.0),
        ImageFit::Contain | ImageFit::ScaleDown => (dst_w_px / nw).min(dst_h_px / nh).min(1.0),
    };
    if scale >= 1.0 {
        return 0;
    }
    let needed_max = (nat_max as f32 * scale).ceil().max(1.0) as u32;
    if needed_max >= nat_max {
        return 0;
    }
    let bucket = quantize_decode_bucket(needed_max);
    if bucket == 0 || (bucket as u32) >= nat_max {
        0
    } else {
        bucket
    }
}

/// Computes aspect-preserving target dimensions for scaling `(nat_w, nat_h)` down to `max_edge`
/// (never upscaling; `max_edge == 0` returns `(nat_w, nat_h)`).
#[inline]
pub const fn compute_scaled_dimensions(nat_w: u32, nat_h: u32, max_edge: u32) -> (u32, u32) {
    if max_edge == 0 || nat_w == 0 || nat_h == 0 {
        return (nat_w, nat_h);
    }
    let nat_max = if nat_w >= nat_h { nat_w } else { nat_h };
    if nat_max <= max_edge {
        return (nat_w, nat_h);
    }
    if nat_w >= nat_h {
        let dst_w = max_edge;
        let scaled_h = ((nat_h as u64 * dst_w as u64) + (nat_w as u64 / 2)) / (nat_w as u64);
        let dst_h = if scaled_h == 0 { 1 } else { scaled_h as u32 };
        (dst_w, dst_h)
    } else {
        let dst_h = max_edge;
        let scaled_w = ((nat_w as u64 * dst_h as u64) + (nat_h as u64 / 2)) / (nat_h as u64);
        let dst_w = if scaled_w == 0 { 1 } else { scaled_w as u32 };
        (dst_w, dst_h)
    }
}

/// Computes the unclipped destination rect `[dst_x, dst_y, dst_w, dst_h]` relative to a `(dw, dh)`
/// box for an image with natural size `(nw, nh)` under `fit`.
///
/// Unlike [`compute_image_placement`], `ImageFit::Cover` and oversized `ImageFit::None` extend
/// outside `(0, 0, dw, dh)` so hosts drawing the full source image inside a clipped box never
/// stretch or require a separate source-crop rect.
#[inline]
pub fn unclipped_image_dest_rect(
    dw: f32,
    dh: f32,
    nw: f32,
    nh: f32,
    fit: ImageFit,
) -> Option<[f32; 4]> {
    if !dw.is_finite()
        || !dh.is_finite()
        || !nw.is_finite()
        || !nh.is_finite()
        || dw <= 0.0
        || dh <= 0.0
        || nw <= 0.0
        || nh <= 0.0
    {
        return None;
    }
    let (w, h) = match fit {
        ImageFit::Fill => (dw, dh),
        ImageFit::Contain => {
            let s = (dw / nw).min(dh / nh);
            (nw * s, nh * s)
        }
        ImageFit::Cover => {
            let s = (dw / nw).max(dh / nh);
            (nw * s, nh * s)
        }
        ImageFit::None => (nw, nh),
        ImageFit::ScaleDown => {
            let s = (dw / nw).min(dh / nh).min(1.0);
            (nw * s, nh * s)
        }
    };
    let rect = [(dw - w) * 0.5, (dh - h) * 0.5, w, h];
    rect.iter().all(|v| v.is_finite()).then_some(rect)
}

/// Computes exact source crop and destination rect for rendering an `(img_w, img_h)` image into
/// `dst_rect` under `fit`. The resulting destination rectangle is guaranteed to lie inside
/// `dst_rect`.
pub fn compute_image_placement(
    dst_rect: LayoutRect,
    img_w: u32,
    img_h: u32,
    fit: ImageFit,
) -> Option<ImageDrawPlacement> {
    if dst_rect.width <= 0.0 || dst_rect.height <= 0.0 || img_w == 0 || img_h == 0 {
        return None;
    }
    let iw = img_w as f32;
    let ih = img_h as f32;
    let dw = dst_rect.width;
    let dh = dst_rect.height;

    let effective_fit = match fit {
        ImageFit::ScaleDown => {
            if iw > dw || ih > dh {
                ImageFit::Contain
            } else {
                ImageFit::None
            }
        }
        other => other,
    };

    match effective_fit {
        ImageFit::Fill => Some(ImageDrawPlacement {
            src_x: 0.0,
            src_y: 0.0,
            src_w: iw,
            src_h: ih,
            dst_x: dst_rect.x,
            dst_y: dst_rect.y,
            dst_w: dw,
            dst_h: dh,
        }),
        ImageFit::Contain => {
            let scale = (dw / iw).min(dh / ih);
            let out_w = (iw * scale).max(0.0);
            let out_h = (ih * scale).max(0.0);
            Some(ImageDrawPlacement {
                src_x: 0.0,
                src_y: 0.0,
                src_w: iw,
                src_h: ih,
                dst_x: dst_rect.x + (dw - out_w) * 0.5,
                dst_y: dst_rect.y + (dh - out_h) * 0.5,
                dst_w: out_w,
                dst_h: out_h,
            })
        }
        ImageFit::Cover => {
            let scale = (dw / iw).max(dh / ih);
            let src_w = (dw / scale).clamp(0.0, iw);
            let src_h = (dh / scale).clamp(0.0, ih);
            Some(ImageDrawPlacement {
                src_x: (iw - src_w) * 0.5,
                src_y: (ih - src_h) * 0.5,
                src_w,
                src_h,
                dst_x: dst_rect.x,
                dst_y: dst_rect.y,
                dst_w: dw,
                dst_h: dh,
            })
        }
        ImageFit::None | ImageFit::ScaleDown => {
            let unclipped_x = dst_rect.x + (dw - iw) * 0.5;
            let unclipped_y = dst_rect.y + (dh - ih) * 0.5;
            let clip_x0 = unclipped_x.max(dst_rect.x);
            let clip_y0 = unclipped_y.max(dst_rect.y);
            let clip_x1 = (unclipped_x + iw).min(dst_rect.x + dw);
            let clip_y1 = (unclipped_y + ih).min(dst_rect.y + dh);
            let vis_w = clip_x1 - clip_x0;
            let vis_h = clip_y1 - clip_y0;
            if vis_w <= 0.0 || vis_h <= 0.0 {
                return None;
            }
            Some(ImageDrawPlacement {
                src_x: (clip_x0 - unclipped_x).clamp(0.0, iw),
                src_y: (clip_y0 - unclipped_y).clamp(0.0, ih),
                src_w: vis_w.min(iw),
                src_h: vis_h.min(ih),
                dst_x: clip_x0,
                dst_y: clip_y0,
                dst_w: vis_w,
                dst_h: vis_h,
            })
        }
    }
}

/// Computes exact source crop and destination rect for rendering a downscaled `(dec_w, dec_h)`
/// texture whose original natural dimensions are `(nat_w, nat_h)` into `dst_rect` under `fit`.
///
/// `ImageFit::ScaleDown` and `ImageFit::None` evaluate against natural dimensions while `src_x/y/w/h`
/// are scaled into decoded texture coordinates so downscaling never shrinks layout placement.
pub fn compute_image_placement_scaled(
    dst_rect: LayoutRect,
    nat_w: u32,
    nat_h: u32,
    dec_w: u32,
    dec_h: u32,
    fit: ImageFit,
) -> Option<ImageDrawPlacement> {
    if dec_w == 0 || dec_h == 0 {
        return None;
    }
    let mut placement = compute_image_placement(dst_rect, nat_w, nat_h, fit)?;
    if dec_w != nat_w || dec_h != nat_h {
        let sx = dec_w as f32 / nat_w as f32;
        let sy = dec_h as f32 / nat_h as f32;
        placement.src_x = (placement.src_x * sx).clamp(0.0, dec_w as f32);
        placement.src_y = (placement.src_y * sy).clamp(0.0, dec_h as f32);
        placement.src_w = (placement.src_w * sx).clamp(0.0, dec_w as f32 - placement.src_x);
        placement.src_h = (placement.src_h * sy).clamp(0.0, dec_h as f32 - placement.src_y);
    }
    Some(placement)
}

/// Platform-agnostic resolved resampling mode for raster/GPU backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedSampling {
    Nearest,
    Linear,
    Trilinear,
    Cubic,
}

/// Resolves a semantic [`ImageSampling`] intent into a concrete sampling mode given whether the
/// draw is an exact 1:1 pixel copy (`is_exact`) or downscaling (`is_minifying`).
#[inline]
pub const fn resolve_sampling_mode(
    sampling: ImageSampling,
    is_exact: bool,
    is_minifying: bool,
) -> ResolvedSampling {
    match (sampling, is_exact, is_minifying) {
        (ImageSampling::Nearest, _, _) | (ImageSampling::Auto | ImageSampling::High, true, _) => {
            ResolvedSampling::Nearest
        }
        (ImageSampling::Auto | ImageSampling::High, false, true) => ResolvedSampling::Trilinear,
        (ImageSampling::Linear, _, _) | (ImageSampling::Auto, false, false) => {
            ResolvedSampling::Linear
        }
        (ImageSampling::High, false, false) => ResolvedSampling::Cubic,
    }
}

/// Computes `(is_exact, is_minifying)` from a 4x4 local-to-device transform's 2D linear terms
/// `(m00, m10, m01, m11)` and bottom perspective row `(m30, m31, m33)`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn compute_matrix_sampling_flags(
    m00: f32,
    m10: f32,
    m01: f32,
    m11: f32,
    m30: f32,
    m31: f32,
    m33: f32,
    dst_w: f32,
    dst_h: f32,
    src_w: f32,
    src_h: f32,
    allow_exact: bool,
) -> (bool, bool) {
    let (dst_phys_w, dst_phys_h) = (dst_w * m00.hypot(m10), dst_h * m01.hypot(m11));
    if !dst_phys_w.is_finite() || !dst_phys_h.is_finite() || dst_phys_w <= 1e-4 || dst_phys_h <= 1e-4
    {
        return (false, false);
    }
    let no_persp = m30.abs() < 1e-4 && m31.abs() < 1e-4 && (m33 - 1.0).abs() < 1e-4;
    let axis_pos = no_persp && m10.abs() < 1e-4 && m01.abs() < 1e-4 && m00 > 0.0 && m11 > 0.0;
    let is_exact = allow_exact
        && axis_pos
        && (dst_phys_w - src_w).abs() < 0.01
        && (dst_phys_h - src_h).abs() < 0.01;
    let mut is_minifying = dst_phys_w + 0.5 < src_w || dst_phys_h + 0.5 < src_h;
    if !is_minifying && src_w > 0.0 && src_h > 0.0 {
        let (sx, sy) = (dst_w / src_w, dst_h / src_h);
        let (ux, uy, vx, vy) = (m00 * sx, m10 * sx, m01 * sy, m11 * sy);
        let dot = ux * vx + uy * vy;
        if dot.abs() > 1e-4 {
            let (a, b) = (ux * ux + uy * uy, vx * vx + vy * vy);
            let disc = ((a - b) * (a - b) + 4.0 * dot * dot).sqrt();
            let sigma_min = (0.5 * (a + b - disc)).max(0.0).sqrt();
            let min_src = src_w.min(src_h);
            is_minifying = sigma_min * min_src + 0.5 < min_src;
        }
    }
    (is_exact, is_minifying)
}

#[cfg(test)]
mod unclipped_dest_rect_tests {
    use super::*;

    #[test]
    fn unclipped_image_dest_rect_preserves_cover_and_oversized_none() {
        // Cover: 200x100 natural in 100x100 box -> scale=1.0 -> 200x100 centered at (-50, 0).
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::Cover),
            Some([-50.0, 0.0, 200.0, 100.0])
        );
        // Oversized None: 300x200 natural in 100x100 box -> unclipped 300x200 centered at (-100, -50).
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 300.0, 200.0, ImageFit::None),
            Some([-100.0, -50.0, 300.0, 200.0])
        );
        // Undersized None: 40x20 in 100x100 -> centered at (30, 40).
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 40.0, 20.0, ImageFit::None),
            Some([30.0, 40.0, 40.0, 20.0])
        );
        // Contain: 200x100 in 100x100 -> 100x50 centered at (0, 25).
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::Contain),
            Some([0.0, 25.0, 100.0, 50.0])
        );
        // Fill: stretches to box.
        assert_eq!(
            unclipped_image_dest_rect(100.0, 60.0, 200.0, 100.0, ImageFit::Fill),
            Some([0.0, 0.0, 100.0, 60.0])
        );
        // ScaleDown: shrinks oversized like Contain, keeps undersized like None.
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::ScaleDown),
            Some([0.0, 25.0, 100.0, 50.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 40.0, 20.0, ImageFit::ScaleDown),
            Some([30.0, 40.0, 40.0, 20.0])
        );
        // Degenerate, negative, non-finite, and overflow-to-infinity dimensions return None.
        assert_eq!(unclipped_image_dest_rect(0.0, 100.0, 50.0, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(100.0, 100.0, 0.0, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(-10.0, 100.0, 50.0, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(100.0, -10.0, 50.0, 50.0, ImageFit::Contain), None);
        assert_eq!(unclipped_image_dest_rect(100.0, 100.0, -50.0, 50.0, ImageFit::Fill), None);
        assert_eq!(unclipped_image_dest_rect(100.0, 100.0, 50.0, -50.0, ImageFit::None), None);
        assert_eq!(unclipped_image_dest_rect(f32::NAN, 100.0, 50.0, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(100.0, 100.0, f32::INFINITY, 50.0, ImageFit::None), None);
        assert_eq!(unclipped_image_dest_rect(f32::NEG_INFINITY, 100.0, 50.0, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(100.0, 100.0, 50.0, f32::NEG_INFINITY, ImageFit::Contain), None);
        // Overflow-to-infinity in scale ratio (`dw / nw` overflows f32::MAX).
        assert_eq!(unclipped_image_dest_rect(f32::MAX, 100.0, 1e-30, 50.0, ImageFit::Cover), None);
        assert_eq!(unclipped_image_dest_rect(f32::MAX, f32::MAX, 1e-30, 1e-30, ImageFit::Contain), None);
    }
}
