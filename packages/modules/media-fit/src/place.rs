//! Pure aspect-preserving [`ImageFit`] placement, dimension scaling, and [`ImageSampling`]
//! resolution math. Zero platform or layout-engine dependencies.

use crate::{ImageFit, ImageSampling};

/// Source-to-destination mapping produced by [`compute_placement`] / [`compute_placement_scaled`]
/// for a given [`ImageFit`].
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{compute_placement, ImageFit};
///
/// let p = compute_placement(10.0, 20.0, 100.0, 100.0, 200, 100, ImageFit::Contain).unwrap();
/// assert_eq!((p.dst_x, p.dst_y, p.dst_w, p.dst_h), (10.0, 45.0, 100.0, 50.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImagePlacement {
    /// Left offset in source image pixels.
    pub src_x: f32,
    /// Top offset in source image pixels.
    pub src_y: f32,
    /// Width of the sampled source region in pixels.
    pub src_w: f32,
    /// Height of the sampled source region in pixels.
    pub src_h: f32,
    /// Left coordinate of the destination rectangle in layout space.
    pub dst_x: f32,
    /// Top coordinate of the destination rectangle in layout space.
    pub dst_y: f32,
    /// Width of the destination rectangle in layout space.
    pub dst_w: f32,
    /// Height of the destination rectangle in layout space.
    pub dst_h: f32,
}

/// Computes aspect-preserving target dimensions for scaling `(nat_w, nat_h)` down to `max_edge`
/// (never upscaling; `max_edge == 0` returns `(nat_w, nat_h)`).
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::compute_scaled_dimensions;
///
/// assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
/// assert_eq!(compute_scaled_dimensions(100, 50, 512), (100, 50));
/// ```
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
/// Unlike [`compute_placement`], `ImageFit::Cover` and oversized `ImageFit::None` extend outside
/// `(0, 0, dw, dh)` so hosts drawing the full source image inside a clipped box never stretch or
/// require a separate source-crop rect.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{unclipped_image_dest_rect, ImageFit};
///
/// assert_eq!(
///     unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::Cover),
///     Some([-50.0, 0.0, 200.0, 100.0]),
/// );
/// ```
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
/// `(dst_x, dst_y, dst_w, dst_h)` under `fit`. The resulting destination rectangle is guaranteed
/// to lie inside `(dst_x, dst_y, dst_w, dst_h)`.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{compute_placement, ImageFit};
///
/// let p = compute_placement(0.0, 0.0, 100.0, 100.0, 200, 100, ImageFit::Cover).unwrap();
/// assert_eq!((p.src_x, p.src_w, p.dst_w), (50.0, 100.0, 100.0));
/// ```
pub fn compute_placement(
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
    img_w: u32,
    img_h: u32,
    fit: ImageFit,
) -> Option<ImagePlacement> {
    if !dst_x.is_finite()
        || !dst_y.is_finite()
        || !dst_w.is_finite()
        || !dst_h.is_finite()
        || dst_w <= 0.0
        || dst_h <= 0.0
        || img_w == 0
        || img_h == 0
    {
        return None;
    }
    let iw = img_w as f32;
    let ih = img_h as f32;

    let effective_fit = match fit {
        ImageFit::ScaleDown => {
            if iw > dst_w || ih > dst_h {
                ImageFit::Contain
            } else {
                ImageFit::None
            }
        }
        other => other,
    };

    let p = match effective_fit {
        ImageFit::Fill => ImagePlacement {
            src_x: 0.0,
            src_y: 0.0,
            src_w: iw,
            src_h: ih,
            dst_x,
            dst_y,
            dst_w,
            dst_h,
        },
        ImageFit::Contain => {
            let scale = (dst_w / iw).min(dst_h / ih);
            let out_w = (iw * scale).max(0.0);
            let out_h = (ih * scale).max(0.0);
            ImagePlacement {
                src_x: 0.0,
                src_y: 0.0,
                src_w: iw,
                src_h: ih,
                dst_x: dst_x + (dst_w - out_w) * 0.5,
                dst_y: dst_y + (dst_h - out_h) * 0.5,
                dst_w: out_w,
                dst_h: out_h,
            }
        }
        ImageFit::Cover => {
            let scale = (dst_w / iw).max(dst_h / ih);
            let src_w = (dst_w / scale).clamp(0.0, iw);
            let src_h = (dst_h / scale).clamp(0.0, ih);
            ImagePlacement {
                src_x: (iw - src_w) * 0.5,
                src_y: (ih - src_h) * 0.5,
                src_w,
                src_h,
                dst_x,
                dst_y,
                dst_w,
                dst_h,
            }
        }
        ImageFit::None | ImageFit::ScaleDown => {
            let unclipped_x = dst_x + (dst_w - iw) * 0.5;
            let unclipped_y = dst_y + (dst_h - ih) * 0.5;
            let clip_x0 = unclipped_x.max(dst_x);
            let clip_y0 = unclipped_y.max(dst_y);
            let clip_x1 = (unclipped_x + iw).min(dst_x + dst_w);
            let clip_y1 = (unclipped_y + ih).min(dst_y + dst_h);
            let vis_w = clip_x1 - clip_x0;
            let vis_h = clip_y1 - clip_y0;
            if !(vis_w > 0.0 && vis_h > 0.0) || !vis_w.is_finite() || !vis_h.is_finite() {
                return None;
            }
            ImagePlacement {
                src_x: (clip_x0 - unclipped_x).clamp(0.0, iw),
                src_y: (clip_y0 - unclipped_y).clamp(0.0, ih),
                src_w: vis_w.min(iw),
                src_h: vis_h.min(ih),
                dst_x: clip_x0,
                dst_y: clip_y0,
                dst_w: vis_w,
                dst_h: vis_h,
            }
        }
    };
    let all_finite = [p.src_x, p.src_y, p.src_w, p.src_h, p.dst_x, p.dst_y, p.dst_w, p.dst_h]
        .iter()
        .all(|v| v.is_finite());
    all_finite.then_some(p)
}

/// Computes exact source crop and destination rect for rendering a downscaled `(dec_w, dec_h)`
/// texture whose original natural dimensions are `(nat_w, nat_h)` into `(dst_x, dst_y, dst_w, dst_h)`
/// under `fit`.
///
/// `ImageFit::ScaleDown` and `ImageFit::None` evaluate against natural dimensions while `src_x/y/w/h`
/// are scaled into decoded texture coordinates so downscaling never shrinks layout placement.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{compute_placement_scaled, ImageFit};
///
/// let p = compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 400, 200, 200, 100, ImageFit::Cover)
///     .unwrap();
/// assert_eq!((p.src_x, p.src_w, p.src_h), (50.0, 100.0, 100.0));
/// ```
#[allow(clippy::too_many_arguments)]
pub fn compute_placement_scaled(
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
    nat_w: u32,
    nat_h: u32,
    dec_w: u32,
    dec_h: u32,
    fit: ImageFit,
) -> Option<ImagePlacement> {
    if dec_w == 0 || dec_h == 0 {
        return None;
    }
    let mut placement = compute_placement(dst_x, dst_y, dst_w, dst_h, nat_w, nat_h, fit)?;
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
    /// Nearest-neighbor point sampling.
    Nearest,
    /// Bilinear texture filtering.
    Linear,
    /// Linear filtering with mipmap blending for minification.
    Trilinear,
    /// High-quality bicubic resampling for magnification.
    Cubic,
}

/// Resolves a semantic [`ImageSampling`] intent into a concrete sampling mode given whether the
/// draw is an exact 1:1 pixel copy (`is_exact`) or downscaling (`is_minifying`).
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{resolve_sampling_mode, ImageSampling, ResolvedSampling};
///
/// assert_eq!(resolve_sampling_mode(ImageSampling::Auto, true, false), ResolvedSampling::Nearest);
/// assert_eq!(resolve_sampling_mode(ImageSampling::Auto, false, true), ResolvedSampling::Trilinear);
/// ```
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
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::compute_matrix_sampling_flags;
///
/// // Identity transform with matching 64x64 source and destination is an exact 1:1 draw.
/// assert_eq!(
///     compute_matrix_sampling_flags(1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0, true),
///     (true, false),
/// );
/// ```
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
mod tests {
    use super::*;

    #[test]
    fn unclipped_image_dest_rect_preserves_cover_and_oversized_none() {
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::Cover),
            Some([-50.0, 0.0, 200.0, 100.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 300.0, 200.0, ImageFit::None),
            Some([-100.0, -50.0, 300.0, 200.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 40.0, 20.0, ImageFit::None),
            Some([30.0, 40.0, 40.0, 20.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::Contain),
            Some([0.0, 25.0, 100.0, 50.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 60.0, 200.0, 100.0, ImageFit::Fill),
            Some([0.0, 0.0, 100.0, 60.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 200.0, 100.0, ImageFit::ScaleDown),
            Some([0.0, 25.0, 100.0, 50.0])
        );
        assert_eq!(
            unclipped_image_dest_rect(100.0, 100.0, 40.0, 20.0, ImageFit::ScaleDown),
            Some([30.0, 40.0, 40.0, 20.0])
        );
        for args in [
            (0.0, 100.0, 50.0, 50.0, ImageFit::Cover),
            (100.0, 100.0, 0.0, 50.0, ImageFit::Cover),
            (-10.0, 100.0, 50.0, 50.0, ImageFit::Cover),
            (100.0, -10.0, 50.0, 50.0, ImageFit::Contain),
            (100.0, 100.0, -50.0, 50.0, ImageFit::Fill),
            (100.0, 100.0, 50.0, -50.0, ImageFit::None),
            (f32::NAN, 100.0, 50.0, 50.0, ImageFit::Cover),
            (100.0, 100.0, f32::INFINITY, 50.0, ImageFit::None),
            (f32::NEG_INFINITY, 100.0, 50.0, 50.0, ImageFit::Cover),
            (100.0, 100.0, 50.0, f32::NEG_INFINITY, ImageFit::Contain),
            (f32::MAX, 100.0, 1e-30, 50.0, ImageFit::Cover),
            (f32::MAX, f32::MAX, 1e-30, 1e-30, ImageFit::Contain),
        ] {
            assert_eq!(unclipped_image_dest_rect(args.0, args.1, args.2, args.3, args.4), None);
        }
    }

    #[test]
    fn compute_placement_all_modes_and_scaled() {
        let cover = compute_placement(10.0, 20.0, 100.0, 100.0, 200, 100, ImageFit::Cover).unwrap();
        assert_eq!(
            cover,
            ImagePlacement {
                src_x: 50.0,
                src_y: 0.0,
                src_w: 100.0,
                src_h: 100.0,
                dst_x: 10.0,
                dst_y: 20.0,
                dst_w: 100.0,
                dst_h: 100.0,
            }
        );

        let contain =
            compute_placement(10.0, 20.0, 100.0, 100.0, 200, 100, ImageFit::Contain).unwrap();
        assert_eq!(
            contain,
            ImagePlacement {
                src_x: 0.0,
                src_y: 0.0,
                src_w: 200.0,
                src_h: 100.0,
                dst_x: 10.0,
                dst_y: 45.0,
                dst_w: 100.0,
                dst_h: 50.0,
            }
        );

        let none_clip =
            compute_placement(0.0, 0.0, 100.0, 100.0, 300, 200, ImageFit::None).unwrap();
        assert_eq!(
            none_clip,
            ImagePlacement {
                src_x: 100.0,
                src_y: 50.0,
                src_w: 100.0,
                src_h: 100.0,
                dst_x: 0.0,
                dst_y: 0.0,
                dst_w: 100.0,
                dst_h: 100.0,
            }
        );

        let scale_down_small =
            compute_placement(0.0, 0.0, 100.0, 100.0, 40, 20, ImageFit::ScaleDown).unwrap();
        assert_eq!(scale_down_small.dst_x, 30.0);
        assert_eq!(scale_down_small.dst_y, 40.0);
        assert_eq!(scale_down_small.dst_w, 40.0);
        assert_eq!(scale_down_small.dst_h, 20.0);

        let scaled =
            compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 400, 200, 200, 100, ImageFit::Cover)
                .unwrap();
        assert_eq!(scaled.src_x, 50.0);
        assert_eq!(scaled.src_w, 100.0);
        assert_eq!(scaled.src_h, 100.0);
        assert_eq!(compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 400, 200, 0, 100, ImageFit::Cover), None);
        assert_eq!(compute_placement(f32::NAN, 0.0, 100.0, 100.0, 10, 10, ImageFit::Fill), None);
        // Overflow / Inf / extreme-range guards never emit NaN or +Inf.
        for fit in [ImageFit::None, ImageFit::Contain, ImageFit::ScaleDown] {
            assert_eq!(compute_placement(f32::MAX, 0.0, f32::MAX, 100.0, 100, 100, fit), None);
        }
        assert_eq!(compute_placement(0.0, 0.0, f32::MAX, 1e-30, 1, 1, ImageFit::Cover).map(|p| p.src_w.is_finite() && p.src_h.is_finite()), Some(true));
        assert_eq!(compute_placement(f32::MAX, f32::MAX, 1e-30, 1e-30, 10, 10, ImageFit::None), None);
    }

    #[test]
    fn scaled_dimensions_and_sampling_resolution() {
        assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
        assert_eq!(compute_scaled_dimensions(2000, 4000, 512), (256, 512));
        assert_eq!(compute_scaled_dimensions(100, 50, 512), (100, 50));
        assert_eq!(compute_scaled_dimensions(100, 50, 0), (100, 50));
        assert_eq!(compute_scaled_dimensions(10000, 1, 64), (64, 1));

        assert_eq!(resolve_sampling_mode(ImageSampling::Nearest, false, true), ResolvedSampling::Nearest);
        assert_eq!(resolve_sampling_mode(ImageSampling::Auto, true, false), ResolvedSampling::Nearest);
        assert_eq!(resolve_sampling_mode(ImageSampling::Auto, false, true), ResolvedSampling::Trilinear);
        assert_eq!(resolve_sampling_mode(ImageSampling::Auto, false, false), ResolvedSampling::Linear);
        assert_eq!(resolve_sampling_mode(ImageSampling::Linear, true, true), ResolvedSampling::Linear);
        assert_eq!(resolve_sampling_mode(ImageSampling::High, true, false), ResolvedSampling::Nearest);
        assert_eq!(resolve_sampling_mode(ImageSampling::High, false, true), ResolvedSampling::Trilinear);
        assert_eq!(resolve_sampling_mode(ImageSampling::High, false, false), ResolvedSampling::Cubic);

        assert_eq!(
            compute_matrix_sampling_flags(1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0, true),
            (true, false)
        );
        assert_eq!(
            compute_matrix_sampling_flags(0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0, true),
            (false, true)
        );
        assert_eq!(
            compute_matrix_sampling_flags(2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0, true),
            (false, false)
        );
        // Perspective disables exact 1:1.
        assert_eq!(
            compute_matrix_sampling_flags(1.0, 0.0, 0.0, 1.0, 0.01, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0, true),
            (false, false)
        );
    }
}
