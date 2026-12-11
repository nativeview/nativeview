//! Zero-allocation steady-state image placement, resampling, and `SrcIn` tint composition for
//! terminal raster submission.

use nativeview_abi::ColorRgba;
use nativeview_image::{
    compute_placement_scaled, DecodedImage, ImageFit, ImageSampling,
};

/// Upper edge cap for terminal raster targets so unusually large TTYs cannot OOM a leaf buffer.
pub(crate) const MAX_TUI_IMAGE_EDGE: u32 = 2048;

/// Cache key identifying the last resampled RGBA8 frame held in [`ImageScratch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResampleKey {
    pub decoded_id: u64,
    pub dst_w: u32,
    pub dst_h: u32,
    pub fit: ImageFit,
    pub sampling: ImageSampling,
    pub tint: Option<[u8; 4]>,
}

/// Reusable RGBA8 scratch buffer avoiding heap allocations across steady-state frames.
#[derive(Default)]
pub(crate) struct ImageScratch {
    pub key: Option<ResampleKey>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl ImageScratch {
    /// Returns the cached RGBA8 buffer for `key`, or resamples `decoded` into `self.rgba` once.
    pub(crate) fn get_or_compose(
        &mut self,
        decoded: &DecodedImage,
        dst_w: u32,
        dst_h: u32,
        fit: ImageFit,
        sampling: ImageSampling,
        tint: Option<ColorRgba>,
    ) -> Option<(&[u8], u32, u32)> {
        let dst_w = dst_w.clamp(1, MAX_TUI_IMAGE_EDGE);
        let dst_h = dst_h.clamp(1, MAX_TUI_IMAGE_EDGE);
        let key = ResampleKey {
            decoded_id: decoded.id(),
            dst_w,
            dst_h,
            fit,
            sampling,
            tint: tint.map(|c| [c.r, c.g, c.b, c.a]),
        };
        if self.key == Some(key)
            && self.width == dst_w
            && self.height == dst_h
            && self.rgba.len() == (dst_w as usize) * (dst_h as usize) * 4
        {
            return Some((&self.rgba, self.width, self.height));
        }

        compose_fitted_rgba(decoded, dst_w, dst_h, fit, sampling, tint, &mut self.rgba)?;
        self.key = Some(key);
        self.width = dst_w;
        self.height = dst_h;
        Some((&self.rgba, dst_w, dst_h))
    }
}

/// Composes `decoded` into a tightly packed `dst_w × dst_h` straight-alpha RGBA8 buffer inside
/// `scratch`, applying [`compute_placement_scaled`], nearest or bilinear sampling, and optional
/// `SrcIn` tinting.
pub(crate) fn compose_fitted_rgba(
    decoded: &DecodedImage,
    dst_w: u32,
    dst_h: u32,
    fit: ImageFit,
    sampling: ImageSampling,
    tint: Option<ColorRgba>,
    scratch: &mut Vec<u8>,
) -> Option<()> {
    let src_w = decoded.width();
    let src_h = decoded.height();
    let src_rgba = decoded.rgba();
    let expected_src = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 || src_rgba.len() < expected_src {
        return None;
    }

    let Some(placement) = compute_placement_scaled(
        0.0,
        0.0,
        dst_w as f32,
        dst_h as f32,
        decoded.natural_width().max(1),
        decoded.natural_height().max(1),
        src_w,
        src_h,
        fit,
    ) else {
        let out_len = (dst_w as usize).checked_mul(dst_h as usize)?.checked_mul(4)?;
        scratch.clear();
        scratch.resize(out_len, 0);
        return Some(());
    };

    let out_len = (dst_w as usize).checked_mul(dst_h as usize)?.checked_mul(4)?;
    scratch.clear();
    scratch.resize(out_len, 0);

    if !placement.dst_w.is_finite()
        || !placement.dst_h.is_finite()
        || placement.dst_w <= 0.0
        || placement.dst_h <= 0.0
        || !placement.src_w.is_finite()
        || !placement.src_h.is_finite()
        || placement.src_w <= 0.0
        || placement.src_h <= 0.0
    {
        return Some(());
    }

    let x0 = (placement.dst_x.floor() as i64).clamp(0, i64::from(dst_w)) as u32;
    let y0 = (placement.dst_y.floor() as i64).clamp(0, i64::from(dst_h)) as u32;
    let x1 = ((placement.dst_x + placement.dst_w).ceil() as i64).clamp(0, i64::from(dst_w)) as u32;
    let y1 = ((placement.dst_y + placement.dst_h).ceil() as i64).clamp(0, i64::from(dst_h)) as u32;
    if x0 >= x1 || y0 >= y1 {
        return Some(());
    }

    let nearest = matches!(sampling, ImageSampling::Nearest);
    let inv_dst_w = placement.src_w / placement.dst_w;
    let inv_dst_h = placement.src_h / placement.dst_h;
    let max_sx = src_w - 1;
    let max_sy = src_h - 1;

    for dy in y0..y1 {
        let sy_f = placement.src_y + ((dy as f32 + 0.5) - placement.dst_y) * inv_dst_h;
        let row_off = (dy as usize) * (dst_w as usize) * 4;
        for dx in x0..x1 {
            let sx_f = placement.src_x + ((dx as f32 + 0.5) - placement.dst_x) * inv_dst_w;
            let mut px = if nearest {
                sample_nearest(src_rgba, src_w, max_sx, max_sy, sx_f, sy_f)
            } else {
                sample_bilinear(src_rgba, src_w, max_sx, max_sy, sx_f, sy_f)
            };
            if let Some(t) = tint {
                px = apply_src_in_tint(px, t);
            }
            let off = row_off + (dx as usize) * 4;
            scratch[off..off + 4].copy_from_slice(&px);
        }
    }

    Some(())
}

#[inline]
fn sample_nearest(
    src: &[u8],
    src_w: u32,
    max_sx: u32,
    max_sy: u32,
    sx_f: f32,
    sy_f: f32,
) -> [u8; 4] {
    let sx = (sx_f.floor() as i64).clamp(0, i64::from(max_sx)) as u32;
    let sy = (sy_f.floor() as i64).clamp(0, i64::from(max_sy)) as u32;
    let off = ((sy as usize) * (src_w as usize) + (sx as usize)) * 4;
    [src[off], src[off + 1], src[off + 2], src[off + 3]]
}

#[inline]
fn sample_bilinear(
    src: &[u8],
    src_w: u32,
    max_sx: u32,
    max_sy: u32,
    sx_f: f32,
    sy_f: f32,
) -> [u8; 4] {
    let gx = (sx_f - 0.5).clamp(0.0, max_sx as f32);
    let gy = (sy_f - 0.5).clamp(0.0, max_sy as f32);
    let x0 = gx.floor() as u32;
    let y0 = gy.floor() as u32;
    let x1 = (x0 + 1).min(max_sx);
    let y1 = (y0 + 1).min(max_sy);
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;

    let p00 = read_px(src, src_w, x0, y0);
    let p10 = read_px(src, src_w, x1, y0);
    let p01 = read_px(src, src_w, x0, y1);
    let p11 = read_px(src, src_w, x1, y1);

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    // Alpha-weighted interpolation avoids dark fringes along transparent edges.
    let a00 = f32::from(p00[3]) * w00;
    let a10 = f32::from(p10[3]) * w10;
    let a01 = f32::from(p01[3]) * w01;
    let a11 = f32::from(p11[3]) * w11;
    let a_sum = a00 + a10 + a01 + a11;
    if a_sum <= 1e-4 {
        return [0, 0, 0, 0];
    }
    let inv_a = 1.0 / a_sum;
    let r = (f32::from(p00[0]) * a00
        + f32::from(p10[0]) * a10
        + f32::from(p01[0]) * a01
        + f32::from(p11[0]) * a11)
        * inv_a;
    let g = (f32::from(p00[1]) * a00
        + f32::from(p10[1]) * a10
        + f32::from(p01[1]) * a01
        + f32::from(p11[1]) * a11)
        * inv_a;
    let b = (f32::from(p00[2]) * a00
        + f32::from(p10[2]) * a10
        + f32::from(p01[2]) * a01
        + f32::from(p11[2]) * a11)
        * inv_a;
    [
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
        a_sum.round().clamp(0.0, 255.0) as u8,
    ]
}

#[inline]
fn read_px(src: &[u8], src_w: u32, x: u32, y: u32) -> [u8; 4] {
    let off = ((y as usize) * (src_w as usize) + (x as usize)) * 4;
    [src[off], src[off + 1], src[off + 2], src[off + 3]]
}

#[inline]
fn apply_src_in_tint(px: [u8; 4], tint: ColorRgba) -> [u8; 4] {
    let a = ((u16::from(px[3]) * u16::from(tint.a) + 127) / 255) as u8;
    if a == 0 {
        [0, 0, 0, 0]
    } else {
        [tint.r, tint.g, tint.b, a]
    }
}
