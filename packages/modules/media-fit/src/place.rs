//! Pure [`Framing`] placement, dimension scaling, and [`ImageSampling`]
//! resolution math. Zero platform or layout-engine dependencies.

use crate::{Framing, ImageSampling};

/// Where framed content lands in its box, from [`compute_placement`] /
/// [`compute_placement_scaled`].
///
/// Hosts that can sample a source sub-rectangle draw `src_*` into `dst_*`. Hosts that can only
/// draw a whole image (a layer's contents, an image matrix) draw it into `image_*` and clip to
/// `dst_*`; both produce the same pixels.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{compute_placement, ImageFit};
///
/// let p = compute_placement(10.0, 20.0, 100.0, 100.0, 200.0, 100.0, ImageFit::Contain).unwrap();
/// assert_eq!((p.dst_x, p.dst_y, p.dst_w, p.dst_h), (10.0, 45.0, 100.0, 50.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImagePlacement {
    /// Left offset of the sampled source region, in source image pixels.
    pub src_x: f32,
    /// Top offset of the sampled source region, in source image pixels.
    pub src_y: f32,
    /// Width of the sampled source region, in source image pixels.
    pub src_w: f32,
    /// Height of the sampled source region, in source image pixels.
    pub src_h: f32,
    /// Left coordinate of the visible destination rectangle (inside the box) in layout space.
    pub dst_x: f32,
    /// Top coordinate of the visible destination rectangle in layout space.
    pub dst_y: f32,
    /// Width of the visible destination rectangle in layout space.
    pub dst_w: f32,
    /// Height of the visible destination rectangle in layout space.
    pub dst_h: f32,
    /// Left coordinate of the whole image, unclipped, in layout space.
    pub image_x: f32,
    /// Top coordinate of the whole image, unclipped, in layout space.
    pub image_y: f32,
    /// Width of the whole image, unclipped, in layout space.
    pub image_w: f32,
    /// Height of the whole image, unclipped, in layout space.
    pub image_h: f32,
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

/// Smallest visible extent (layout units) [`compute_placement`] draws; thinner slivers are
/// rounding noise from content that only touches the box.
pub const MIN_VISIBLE: f32 = 1e-4;

/// Frames an `(img_w, img_h)` image into the box `(dst_x, dst_y, dst_w, dst_h)` under `framing`
/// (an [`ImageFit`](crate::ImageFit) alone, or a full [`Framing`]).
///
/// The view box is scaled by the fit, aligned by the position, and clipped to the box. `None` when
/// any input is non-finite or not positive, when the view box frames nothing, or when no pixel of
/// the image lands inside the box.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{compute_placement, Framing, ImageFit, ObjectPosition, ViewBox};
///
/// let p = compute_placement(0.0, 0.0, 100.0, 100.0, 200.0, 100.0, ImageFit::Cover).unwrap();
/// assert_eq!((p.src_x, p.src_w, p.dst_w), (50.0, 100.0, 100.0));
///
/// // The right half of the image, aligned left.
/// let framing = Framing::new(ImageFit::Cover)
///     .with_view_box(ViewBox::new(0.5, 0.0, 0.5, 1.0))
///     .with_position(ObjectPosition::LEFT);
/// let p = compute_placement(0.0, 0.0, 100.0, 50.0, 200.0, 100.0, framing).unwrap();
/// assert_eq!((p.src_x, p.src_w, p.src_h), (100.0, 100.0, 50.0));
/// assert_eq!((p.image_x, p.image_w), (-100.0, 200.0));
/// ```
pub fn compute_placement(
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
    img_w: f32,
    img_h: f32,
    framing: impl Into<Framing>,
) -> Option<ImagePlacement> {
    let framing = framing.into();
    if ![dst_x, dst_y, dst_w, dst_h, img_w, img_h].iter().all(|v| v.is_finite())
        || dst_w <= 0.0
        || dst_h <= 0.0
        || img_w <= 0.0
        || img_h <= 0.0
    {
        return None;
    }
    let [cx, cy, cw, ch] = framing.view_box.resolve(img_w, img_h)?;
    let (fw, fh) = framing.fitted_size(dst_w, dst_h, cw, ch);
    let pos = framing.position.sanitized();
    // The framed part's rectangle and the whole image's, both unclipped.
    let (ux, uy) = (dst_x + (dst_w - fw) * pos.x, dst_y + (dst_h - fh) * pos.y);
    let (sx, sy) = (fw / cw, fh / ch);
    let (image_x, image_y, image_w, image_h) = (ux - cx * sx, uy - cy * sy, img_w * sx, img_h * sy);
    // Visible = box ∩ framed part ∩ image.
    let x0 = dst_x.max(ux).max(image_x);
    let y0 = dst_y.max(uy).max(image_y);
    let x1 = (dst_x + dst_w).min(ux + fw).min(image_x + image_w);
    let y1 = (dst_y + dst_h).min(uy + fh).min(image_y + image_h);
    let (vis_w, vis_h) = (x1 - x0, y1 - y0);
    // Edges that merely touch leave a rounding-noise sliver; count it as nothing visible.
    if !(vis_w > MIN_VISIBLE && vis_h > MIN_VISIBLE) {
        return None;
    }
    // `max(0).min(hi)` rather than `clamp`: NaN from overflowed inputs must not panic.
    let src_x = ((x0 - image_x) / sx).max(0.0).min(img_w);
    let src_y = ((y0 - image_y) / sy).max(0.0).min(img_h);
    let p = ImagePlacement {
        src_x,
        src_y,
        src_w: (vis_w / sx).max(0.0).min(img_w - src_x),
        src_h: (vis_h / sy).max(0.0).min(img_h - src_y),
        dst_x: x0,
        dst_y: y0,
        dst_w: vis_w,
        dst_h: vis_h,
        image_x,
        image_y,
        image_w,
        image_h,
    };
    let all = [
        p.src_x, p.src_y, p.src_w, p.src_h, p.dst_x, p.dst_y, p.dst_w, p.dst_h, p.image_x,
        p.image_y, p.image_w, p.image_h,
    ];
    (all.iter().all(|v| v.is_finite()) && p.src_w > 0.0 && p.src_h > 0.0).then_some(p)
}

/// [`compute_placement`] for a downscaled `(dec_w, dec_h)` texture of an image whose natural size
/// is `(nat_w, nat_h)`: layout uses the natural size (so `ImageFit::None` / `ScaleDown` never
/// shrink) while `src_*` is in decoded texture pixels.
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
    framing: impl Into<Framing>,
) -> Option<ImagePlacement> {
    if dec_w == 0 || dec_h == 0 {
        return None;
    }
    let mut placement =
        compute_placement(dst_x, dst_y, dst_w, dst_h, nat_w as f32, nat_h as f32, framing)?;
    if dec_w != nat_w || dec_h != nat_h {
        let (dw, dh) = (dec_w as f32, dec_h as f32);
        let (sx, sy) = (dw / nat_w as f32, dh / nat_h as f32);
        placement.src_x = (placement.src_x * sx).min(dw);
        placement.src_y = (placement.src_y * sy).min(dh);
        placement.src_w = (placement.src_w * sx).min(dw - placement.src_x);
        placement.src_h = (placement.src_h * sy).min(dh - placement.src_y);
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
