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
/// directly on a premultiplied RGBA8 `Pixmap` in `O(w · h)` time.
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
    let mut col_acc = vec![[0u32; 4]; w];
    for _ in 0..3 {
        box_blur_h(pm.data(), &mut tmp, w, h, radius);
        box_blur_v(&tmp, pm.data_mut(), &mut col_acc, w, h, radius);
    }
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    let row_stride = w * 4;
    let max_x = w - 1;
    let left_copies = (r + 1) as u32;

    for y in 0..h {
        let row = y * row_stride;
        let mut acc = [0u32; 4];
        for c in 0..4 {
            acc[c] = u32::from(src[row + c]) * left_copies;
        }
        for d in 1..=r {
            let off = row + d.min(max_x) * 4;
            for c in 0..4 {
                acc[c] += u32::from(src[off + c]);
            }
        }
        for x in 0..w {
            let out = row + x * 4;
            for c in 0..4 {
                dst[out + c] = ((acc[c] + half) / win) as u8;
            }
            let drop_off = row + x.saturating_sub(r) * 4;
            let add_off = row + (x + r + 1).min(max_x) * 4;
            for c in 0..4 {
                acc[c] = acc[c] + u32::from(src[add_off + c]) - u32::from(src[drop_off + c]);
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], col_acc: &mut [[u32; 4]], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    let row_stride = w * 4;
    let max_y = h - 1;
    let top_copies = (r + 1) as u32;

    for (x, acc) in col_acc.iter_mut().enumerate().take(w) {
        let off = x * 4;
        for c in 0..4 {
            acc[c] = u32::from(src[off + c]) * top_copies;
        }
    }
    for d in 1..=r {
        let row = d.min(max_y) * row_stride;
        for (x, acc) in col_acc.iter_mut().enumerate().take(w) {
            let off = row + x * 4;
            for c in 0..4 {
                acc[c] += u32::from(src[off + c]);
            }
        }
    }

    for y in 0..h {
        let out_row = y * row_stride;
        let drop_row = y.saturating_sub(r) * row_stride;
        let add_row = (y + r + 1).min(max_y) * row_stride;
        for (x, acc) in col_acc.iter_mut().enumerate().take(w) {
            let x4 = x * 4;
            for c in 0..4 {
                dst[out_row + x4 + c] = ((acc[c] + half) / win) as u8;
                acc[c] = acc[c] + u32::from(src[add_row + x4 + c])
                    - u32::from(src[drop_row + x4 + c]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        let win = (2 * r + 1) as u32;
        let half = win / 2;
        for y in 0..h {
            let row = y * w * 4;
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

    fn naive_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        let win = (2 * r + 1) as u32;
        let half = win / 2;
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 4];
                for d in 0..(2 * r + 1) {
                    let sy = y.saturating_add(d).saturating_sub(r).min(h - 1);
                    let off = sy * w * 4 + x * 4;
                    for c in 0..4 {
                        acc[c] += u32::from(src[off + c]);
                    }
                }
                let out = y * w * 4 + x * 4;
                for c in 0..4 {
                    dst[out + c] = ((acc[c] + half) / win) as u8;
                }
            }
        }
    }

    #[test]
    fn sliding_window_box_blur_matches_naive_bit_for_bit() {
        for (w, h, r) in [(1, 1, 3), (2, 5, 4), (7, 9, 2), (16, 12, 8)] {
            let src: Vec<u8> = (0..w * h * 4)
                .map(|i| ((i * 73 + 19) % 256) as u8)
                .collect();
            let mut fast_h = vec![0u8; src.len()];
            let mut ref_h = vec![0u8; src.len()];
            box_blur_h(&src, &mut fast_h, w, h, r);
            naive_blur_h(&src, &mut ref_h, w, h, r);
            assert_eq!(fast_h, ref_h, "horizontal mismatch for {w}x{h} r={r}");

            let mut fast_v = vec![0u8; src.len()];
            let mut ref_v = vec![0u8; src.len()];
            let mut col_acc = vec![[0u32; 4]; w];
            box_blur_v(&fast_h, &mut fast_v, &mut col_acc, w, h, r);
            naive_blur_v(&ref_h, &mut ref_v, w, h, r);
            assert_eq!(fast_v, ref_v, "vertical mismatch for {w}x{h} r={r}");
        }
    }
}
