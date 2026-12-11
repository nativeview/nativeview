//! Layer drop-shadow tinting and separable box-blur helpers for `tiny-skia` SVG replay.

use nativeview_abi::ColorRgba;
use tiny_skia::Pixmap;

/// Replaces RGB channels of `src` with premultiplied `color` modulated by `src` alpha into `dst`.
pub(crate) fn tint_pixmap_alpha(src: &Pixmap, color: ColorRgba, dst: &mut Pixmap) {
    let (src_px, _) = src.data().as_chunks::<4>();
    let (dst_px, _) = dst.data_mut().as_chunks_mut::<4>();
    for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
        let alpha = ((u16::from(s[3]) * u16::from(color.a) + 127) / 255) as u8;
        if alpha == 0 {
            *d = [0, 0, 0, 0];
        } else {
            let r = ((u16::from(color.r) * u16::from(alpha) + 127) / 255) as u8;
            let g = ((u16::from(color.g) * u16::from(alpha) + 127) / 255) as u8;
            let b = ((u16::from(color.b) * u16::from(alpha) + 127) / 255) as u8;
            *d = [r, g, b, alpha];
        }
    }
}

/// Applies a separable 3-pass box blur approximating Gaussian blur of standard deviation `sigma`
/// directly on a premultiplied RGBA8 `Pixmap`.
pub(crate) fn blur_pixmap_in_place(pm: &mut Pixmap, sigma: f32) {
    if !sigma.is_finite() || sigma <= 0.5 {
        return;
    }
    let w = pm.width() as usize;
    let h = pm.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    let radius = ((sigma * 1.5).round() as usize).clamp(1, 32);
    let mut tmp = vec![0u8; w * h * 4];
    for _ in 0..3 {
        box_blur_h(pm.data(), &mut tmp, w, h, radius);
        box_blur_v(&tmp, pm.data_mut(), w, h, radius);
    }
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    let row_stride = w * 4;
    for y in 0..h {
        let row = y * row_stride;
        for x in 0..w {
            let mut acc = [0u32; 4];
            for d in 0..(2 * r + 1) {
                let sx = x.saturating_add(d).saturating_sub(r).min(w - 1);
                let off = row + sx * 4;
                for c in 0..4 {
                    acc[c] += u32::from(src[off + c]);
                }
            }
            let out = row + x * 4;
            for c in 0..4 {
                dst[out + c] = ((acc[c] + half) / win) as u8;
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    let row_stride = w * 4;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for d in 0..(2 * r + 1) {
                let sy = y.saturating_add(d).saturating_sub(r).min(h - 1);
                let off = sy * row_stride + x * 4;
                for c in 0..4 {
                    acc[c] += u32::from(src[off + c]);
                }
            }
            let out = y * row_stride + x * 4;
            for c in 0..4 {
                dst[out + c] = ((acc[c] + half) / win) as u8;
            }
        }
    }
}
