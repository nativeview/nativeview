//! Pure-Rust RGBA8888 crop (rectangular + anti-aliased circular mask) and premultiplied resize
//! (`Nearest`, `Bilinear`, `BoxAverage`) operations.

use crate::cache::{checked_rgba_len, DecodedImage};
use crate::raster::{CropRect, ImageRasterError, ResizeFilter};

/// Crops `img` to `rect` (clamped to image bounds; returns `Err(EmptyCrop)` on `0x0` or
/// out-of-bounds crops). When `circular_mask` is `true`, applies a smooth 1px anti-aliased
/// inscribed ellipse alpha mask.
pub fn crop_image(
    img: &DecodedImage,
    rect: CropRect,
    circular_mask: bool,
) -> Result<DecodedImage, ImageRasterError> {
    let sw = img.width();
    let sh = img.height();
    if sw == 0 || sh == 0 {
        return Err(ImageRasterError::EmptyImage);
    }
    if rect.width == 0 || rect.height == 0 || rect.x >= sw || rect.y >= sh {
        return Err(ImageRasterError::EmptyCrop);
    }
    let cw = rect.width.min(sw - rect.x);
    let ch = rect.height.min(sh - rect.y);
    if cw == 0 || ch == 0 {
        return Err(ImageRasterError::EmptyCrop);
    }
    let out_len = checked_rgba_len(cw, ch).map_err(ImageRasterError::Decode)?;
    let mut out = vec![0u8; out_len];
    let src = img.rgba();
    let swu = sw as usize;
    let cwu = cw as usize;
    let chu = ch as usize;
    let rx = rect.x as usize;
    let ry = rect.y as usize;

    let half_w = (cw as f32) * 0.5;
    let half_h = (ch as f32) * 0.5;
    let inv_rx = 1.0 / half_w.max(0.5);
    let inv_ry = 1.0 / half_h.max(0.5);
    let aa_edge = 1.0 / half_w.min(half_h).max(1.0);

    for dy in 0..chu {
        let src_row = (ry + dy) * swu + rx;
        let dst_row = dy * cwu;
        out[dst_row * 4..(dst_row + cwu) * 4]
            .copy_from_slice(&src[src_row * 4..(src_row + cwu) * 4]);
        if circular_mask {
            let ny = ((dy as f32) + 0.5 - half_h) * inv_ry;
            for dx in 0..cwu {
                let nx = ((dx as f32) + 0.5 - half_w) * inv_rx;
                let dist = (nx * nx + ny * ny).sqrt();
                let cov = ((1.0 + aa_edge * 0.5 - dist) / aa_edge).clamp(0.0, 1.0);
                let a_idx = (dst_row + dx) * 4 + 3;
                out[a_idx] = (f32::from(out[a_idx]) * cov).round() as u8;
            }
        }
    }

    DecodedImage::from_rgba(cw, ch, out).map_err(ImageRasterError::Decode)
}

/// Resizes `img` to `target_w × target_h` using `filter` in premultiplied RGBA space (preventing
/// dark/light halo fringes along transparent edges).
pub fn resize_image(
    img: &DecodedImage,
    target_w: u32,
    target_h: u32,
    filter: ResizeFilter,
) -> Result<DecodedImage, ImageRasterError> {
    let sw = img.width();
    let sh = img.height();
    if sw == 0 || sh == 0 {
        return Err(ImageRasterError::EmptyImage);
    }
    if target_w == 0 || target_h == 0 {
        return Err(ImageRasterError::InvalidDimensions {
            width: target_w,
            height: target_h,
        });
    }
    if sw == target_w && sh == target_h {
        return Ok(img.clone());
    }
    let out_len = checked_rgba_len(target_w, target_h).map_err(ImageRasterError::Decode)?;
    let mut out = vec![0u8; out_len];
    let src = img.rgba();
    let swu = sw as usize;
    let shu = sh as usize;
    let dwu = target_w as usize;
    let dhu = target_h as usize;

    match filter {
        ResizeFilter::Nearest => {
            for dy in 0..dhu {
                let sy = ((dy * shu) / dhu).min(shu - 1);
                for dx in 0..dwu {
                    let sx = ((dx * swu) / dwu).min(swu - 1);
                    let s_off = (sy * swu + sx) * 4;
                    let d_off = (dy * dwu + dx) * 4;
                    out[d_off..d_off + 4].copy_from_slice(&src[s_off..s_off + 4]);
                }
            }
        }
        ResizeFilter::Bilinear => {
            let scale_x = (sw as f32) / (target_w as f32);
            let scale_y = (sh as f32) / (target_h as f32);
            for dy in 0..dhu {
                let fy = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (sh - 1) as f32);
                let y0 = fy.floor() as usize;
                let y1 = (y0 + 1).min(shu - 1);
                let ty = fy - (y0 as f32);
                for dx in 0..dwu {
                    let fx = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (sw - 1) as f32);
                    let x0 = fx.floor() as usize;
                    let x1 = (x0 + 1).min(swu - 1);
                    let tx = fx - (x0 as f32);
                    let samples = [
                        ((y0 * swu + x0) * 4, (1.0 - tx) * (1.0 - ty)),
                        ((y0 * swu + x1) * 4, tx * (1.0 - ty)),
                        ((y1 * swu + x0) * 4, (1.0 - tx) * ty),
                        ((y1 * swu + x1) * 4, tx * ty),
                    ];
                    let (mut pr, mut pg, mut pb, mut pa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    for (off, wt) in samples {
                        let a = f32::from(src[off + 3]) / 255.0;
                        pr += f32::from(src[off]) * a * wt;
                        pg += f32::from(src[off + 1]) * a * wt;
                        pb += f32::from(src[off + 2]) * a * wt;
                        pa += a * wt;
                    }
                    let d_off = (dy * dwu + dx) * 4;
                    if pa > 1e-6 {
                        out[d_off] = (pr / pa).round().clamp(0.0, 255.0) as u8;
                        out[d_off + 1] = (pg / pa).round().clamp(0.0, 255.0) as u8;
                        out[d_off + 2] = (pb / pa).round().clamp(0.0, 255.0) as u8;
                        out[d_off + 3] = (pa * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        ResizeFilter::BoxAverage => {
            let rx = (sw as f32) / (target_w as f32);
            let ry = (sh as f32) / (target_h as f32);
            for dy in 0..dhu {
                let y_lo = (dy as f32) * ry;
                let y_hi = ((dy + 1) as f32) * ry;
                let sy0 = (y_lo.floor() as usize).min(shu - 1);
                let sy1 = (y_hi.ceil() as usize).max(sy0 + 1).min(shu);
                for dx in 0..dwu {
                    let x_lo = (dx as f32) * rx;
                    let x_hi = ((dx + 1) as f32) * rx;
                    let sx0 = (x_lo.floor() as usize).min(swu - 1);
                    let sx1 = (x_hi.ceil() as usize).max(sx0 + 1).min(swu);
                    let (mut pr, mut pg, mut pb, mut pa, mut total_w) =
                        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    for sy in sy0..sy1 {
                        let wy = ((sy + 1) as f32).min(y_hi) - (sy as f32).max(y_lo);
                        if wy <= 0.0 {
                            continue;
                        }
                        for sx in sx0..sx1 {
                            let wx = ((sx + 1) as f32).min(x_hi) - (sx as f32).max(x_lo);
                            if wx <= 0.0 {
                                continue;
                            }
                            let w = wx * wy;
                            let off = (sy * swu + sx) * 4;
                            let a = f32::from(src[off + 3]) / 255.0;
                            pr += f32::from(src[off]) * a * w;
                            pg += f32::from(src[off + 1]) * a * w;
                            pb += f32::from(src[off + 2]) * a * w;
                            pa += a * w;
                            total_w += w;
                        }
                    }
                    let d_off = (dy * dwu + dx) * 4;
                    // Gate on the normalized coverage, never on raw `pa`: strong upscales give each
                    // destination pixel a source footprint far below `1e-6`.
                    if total_w > 0.0 {
                        let avg_a = pa / total_w;
                        if avg_a > 1e-6 && pa > 0.0 {
                            out[d_off] = (pr / pa).round().clamp(0.0, 255.0) as u8;
                            out[d_off + 1] = (pg / pa).round().clamp(0.0, 255.0) as u8;
                            out[d_off + 2] = (pb / pa).round().clamp(0.0, 255.0) as u8;
                            out[d_off + 3] = (avg_a * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        }
    }

    DecodedImage::from_rgba(target_w, target_h, out).map_err(ImageRasterError::Decode)
}

/// Scales `img` down proportionally to fit within `(max_w, max_h)` (no-op if already smaller).
pub fn fit_within(
    img: &DecodedImage,
    max_w: u32,
    max_h: u32,
    filter: ResizeFilter,
) -> Result<DecodedImage, ImageRasterError> {
    if max_w == 0 || max_h == 0 {
        return Err(ImageRasterError::InvalidDimensions {
            width: max_w,
            height: max_h,
        });
    }
    let sw = img.width();
    let sh = img.height();
    if sw <= max_w && sh <= max_h {
        return Ok(img.clone());
    }
    let scale = (max_w as f64 / sw as f64).min(max_h as f64 / sh as f64);
    let dst_w = ((sw as f64 * scale).round() as u32).max(1).min(max_w);
    let dst_h = ((sh as f64 * scale).round() as u32).max(1).min(max_h);
    resize_image(img, dst_w, dst_h, filter)
}
