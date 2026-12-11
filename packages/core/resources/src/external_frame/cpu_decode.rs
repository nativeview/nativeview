//! Platform-agnostic CPU pixel decoding for [`ExternalFrameLease`] (`BGRA8`, `RGBA8`, bi-planar
//! `NV12`, 10-bit MSB-aligned bi-planar `P010` with HLG/PQ soft tone-mapping, and tri-planar
//! `YUV420_888` across Rec.601 / Rec.709 / BT.2020 full and video quantization ranges).

use nativeview_abi::codec::ByteReader;

use super::{
    ExternalFrame, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameTransfer,
};

/// Pixel byte layout produced by [`with_decoded_cpu_frame`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuPixelLayout {
    /// 8-bit premultiplied BGRA pixels (`[B, G, R, A]`).
    Bgra8Premul = 0,
    /// 8-bit premultiplied RGBA pixels (`[R, G, B, A]`).
    Rgba8Premul = 1,
    /// 8-bit opaque BGRA pixels (`[B, G, R, 255]`), e.g. decoded from YUV/P010 planes.
    Bgra8Opaque = 2,
}

/// Decoded CPU pixel view borrowing either a mapped frame plane or caller-owned scratch buffer.
pub struct DecodedCpuFrame<'a> {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Row stride in bytes (`>= width * 4`).
    pub stride: usize,
    /// Pixel byte order and alpha semantics.
    pub layout: CpuPixelLayout,
    /// Borrowed pixel buffer covering `height` rows.
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy)]
struct YuvCoeffs {
    y_off: f32,
    y_scale: f32,
    uv_scale: f32,
    cr_r: f32,
    cb_g: f32,
    cr_g: f32,
    cb_b: f32,
}

#[inline]
fn yuv_matrix(frame: &ExternalFrame) -> (f32, f32, f32, f32) {
    match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601) {
        FrameColorSpace::Rec709 => (1.5748, 0.187_324, 0.468_124, 1.8556),
        FrameColorSpace::Bt2020 => (1.4746, 0.164_553, 0.571_353, 1.8814),
        FrameColorSpace::Rec601
        | FrameColorSpace::Unspecified
        | FrameColorSpace::Srgb
        | FrameColorSpace::DisplayP3 => (1.402, 0.344_136, 0.714_136, 1.772),
    }
}

#[inline]
fn yuv_coeffs(frame: &ExternalFrame) -> YuvCoeffs {
    let full = matches!(frame.color_range_enum(), Some(FrameColorRange::Full));
    let (y_off, y_scale, uv_scale) = if full {
        (0.0, 1.0, 1.0)
    } else {
        (16.0, 255.0 / 219.0, 255.0 / 224.0)
    };
    let (cr_r, cb_g, cr_g, cb_b) = yuv_matrix(frame);
    YuvCoeffs {
        y_off,
        y_scale,
        uv_scale,
        cr_r,
        cb_g,
        cr_g,
        cb_b,
    }
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

#[inline]
fn linear_to_srgb(v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// ITU-R BT.2100 ST 2084 PQ EOTF normalized to SDR diffuse white (`203` nits, peak `10_000 / 203`).
#[inline]
fn pq_eotf_sdr_units(v: f32) -> f32 {
    const M1: f32 = 2610.0 / 16_384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let np = v.clamp(0.0, 1.0).powf(1.0 / M2);
    let num = (np - C1).max(0.0);
    let den = (C2 - C3 * np).max(1e-6);
    (num / den).powf(1.0 / M1) * (10_000.0 / 203.0)
}

/// ARIB STD-B67 / BT.2100 HLG inverse OETF scaled to SDR diffuse white units (`1000 / 203`).
///
/// Intentional CPU SDR-fallback simplification: applies the scene-referred inverse OETF directly
/// (omitting display-dependent system-gamma OOTF `Y^(gamma-1)`) before extended Reinhard soft
/// shoulder compression and sRGB encoding. Hardware GPU paths use full Skia CICP HLG color
/// management instead.
#[inline]
fn hlg_inv_oetf_sdr_units(v: f32) -> f32 {
    const A: f32 = 0.178_832_77;
    const B: f32 = 0.284_668_92;
    const C: f32 = 0.559_910_7;
    let x = v.clamp(0.0, 1.0);
    let e = if x <= 0.5 {
        (x * x) * (1.0 / 3.0)
    } else {
        (((x - C) / A).exp() + B) * (1.0 / 12.0)
    };
    e * (1000.0 / 203.0)
}

/// Hue-preserving max-RGB extended Reinhard soft shoulder tone-map + sRGB OETF to `BGRA8`.
#[inline]
fn tonemap_linear_hdr_to_srgb_bgra8(r: f32, g: f32, b: f32, peak_white: f32) -> [u8; 4] {
    let (r, g, b) = (r.max(0.0), g.max(0.0), b.max(0.0));
    let peak = r.max(g).max(b);
    if peak <= 0.0 {
        return [0, 0, 0, 255];
    }
    let inv_wp2 = 1.0 / (peak_white * peak_white);
    let mapped_peak = (peak * (1.0 + peak * inv_wp2)) / (1.0 + peak);
    let scale = mapped_peak / peak;
    [
        clamp_u8(linear_to_srgb(b * scale) * 255.0),
        clamp_u8(linear_to_srgb(g * scale) * 255.0),
        clamp_u8(linear_to_srgb(r * scale) * 255.0),
        255,
    ]
}

struct P010Layout<'a> {
    y_plane: &'a [u8],
    uv_plane: &'a [u8],
    y_stride: usize,
    uv_stride: usize,
    y_row_bytes: usize,
    uv_row_bytes: usize,
    w: usize,
    h: usize,
    y_off: f32,
    y_inv: f32,
    uv_inv: f32,
    mat: (f32, f32, f32, f32),
}

/// Decodes the validated planes row by row: per row one `Y` reader (a 10-bit-in-16 LE sample per
/// pixel) and one interleaved `CbCr` reader (a sample pair per 2 pixels, read once per pair).
#[inline]
fn decode_p010_rows(p: &P010Layout<'_>, scratch: &mut [u8], mut encode: impl FnMut(f32, f32, f32) -> [u8; 4]) -> Option<()> {
    let (cr_r, cb_g, cr_g, cb_b) = p.mat;
    for (row, dst_row) in scratch.chunks_exact_mut(p.w * 4).take(p.h).enumerate() {
        let y_start = row * p.y_stride;
        let mut y_r = ByteReader::new(p.y_plane.get(y_start..y_start + p.y_row_bytes)?);
        let uv_start = (row >> 1) * p.uv_stride;
        let mut uv_r = ByteReader::new(p.uv_plane.get(uv_start..uv_start + p.uv_row_bytes)?);
        let (mut cb, mut cr) = (0.0, 0.0);
        for (col, px) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if col & 1 == 0 {
                cb = (f32::from(uv_r.read_u16().ok()? >> 6) - 512.0) * p.uv_inv;
                cr = (f32::from(uv_r.read_u16().ok()? >> 6) - 512.0) * p.uv_inv;
            }
            let y = (f32::from(y_r.read_u16().ok()? >> 6) - p.y_off) * p.y_inv;
            *px = encode(y + cr_r * cr, y - cb_g * cb - cr_g * cr, y + cb_b * cb);
        }
    }
    Some(())
}

fn decode_p010(frame: &ExternalFrame, guard: &super::CpuPlanesGuard<'_>, w: usize, h: usize, scratch: &mut Vec<u8>) -> Option<usize> {
    let (y_plane, uv_plane) = (guard.plane(0)?, guard.plane(1)?);
    let (y_stride, uv_stride) = (guard.plane_stride(0)? as usize, guard.plane_stride(1)? as usize);
    let (y_row_bytes, uv_row_bytes) = (w.checked_mul(2)?, w.div_ceil(2).checked_mul(4)?);
    if y_stride < y_row_bytes || uv_stride < uv_row_bytes { return None; }
    let y_needed = y_stride.checked_mul(h - 1)?.checked_add(y_row_bytes)?;
    let uv_needed = uv_stride.checked_mul(h.div_ceil(2) - 1)?.checked_add(uv_row_bytes)?;
    if y_plane.len() < y_needed || uv_plane.len() < uv_needed { return None; }
    let out_len = w.checked_mul(h)?.checked_mul(4)?;
    scratch.resize(out_len, 255);

    let (y_off, y_inv, uv_inv) = if matches!(frame.color_range_enum(), Some(FrameColorRange::Full)) {
        (0.0f32, 1.0f32 / 1023.0, 1.0f32 / 1023.0)
    } else {
        (64.0f32, 1.0f32 / 876.0, 1.0f32 / 896.0)
    };
    let layout = P010Layout {
        y_plane, uv_plane, y_stride, uv_stride, y_row_bytes, uv_row_bytes, w, h,
        y_off, y_inv, uv_inv, mat: yuv_matrix(frame),
    };
    let dst = &mut scratch[..out_len];
    match frame.transfer_enum().unwrap_or(FrameTransfer::Unspecified) {
        FrameTransfer::Pq => decode_p010_rows(&layout, dst, |r, g, b| {
            tonemap_linear_hdr_to_srgb_bgra8(pq_eotf_sdr_units(r), pq_eotf_sdr_units(g), pq_eotf_sdr_units(b), 10_000.0 / 203.0)
        }),
        FrameTransfer::Hlg => decode_p010_rows(&layout, dst, |r, g, b| {
            tonemap_linear_hdr_to_srgb_bgra8(hlg_inv_oetf_sdr_units(r), hlg_inv_oetf_sdr_units(g), hlg_inv_oetf_sdr_units(b), 1000.0 / 203.0)
        }),
        FrameTransfer::Linear => decode_p010_rows(&layout, dst, |r, g, b| {
            [clamp_u8(linear_to_srgb(b) * 255.0), clamp_u8(linear_to_srgb(g) * 255.0), clamp_u8(linear_to_srgb(r) * 255.0), 255]
        }),
        FrameTransfer::Srgb | FrameTransfer::Unspecified => decode_p010_rows(&layout, dst, |r, g, b| {
            [clamp_u8(b * 255.0), clamp_u8(g * 255.0), clamp_u8(r * 255.0), 255]
        }),
    }?;
    Some(out_len)
}

fn decode_yuv420_888(
    frame: &ExternalFrame,
    guard: &super::CpuPlanesGuard<'_>,
    w: usize,
    h: usize,
    scratch: &mut Vec<u8>,
) -> Option<usize> {
    let y_plane = guard.plane(0)?;
    let u_plane = guard.plane(1)?;
    let v_plane = guard.plane(2)?;
    let y_stride = guard.plane_stride(0)? as usize;
    let u_stride = guard.plane_stride(1)? as usize;
    let v_stride = guard.plane_stride(2)? as usize;
    let u_ps = guard
        .plane_pixel_stride(1)
        .filter(|&ps| ps > 0)
        .unwrap_or(frame.planes[1].pixel_stride)
        .max(1) as usize;
    let v_ps = guard
        .plane_pixel_stride(2)
        .filter(|&ps| ps > 0)
        .unwrap_or(frame.planes[2].pixel_stride)
        .max(1) as usize;
    let chroma_w = w.div_ceil(2);
    let chroma_h = h.div_ceil(2);
    let u_row_min = (chroma_w - 1).checked_mul(u_ps)?.checked_add(1)?;
    let v_row_min = (chroma_w - 1).checked_mul(v_ps)?.checked_add(1)?;
    if y_stride < w || u_stride < u_row_min || v_stride < v_row_min {
        return None;
    }
    let y_needed = y_stride.checked_mul(h - 1)?.checked_add(w)?;
    let u_needed = u_stride.checked_mul(chroma_h - 1)?.checked_add(u_row_min)?;
    let v_needed = v_stride.checked_mul(chroma_h - 1)?.checked_add(v_row_min)?;
    if y_plane.len() < y_needed || u_plane.len() < u_needed || v_plane.len() < v_needed {
        return None;
    }
    let out_len = w.checked_mul(h)?.checked_mul(4)?;
    scratch.resize(out_len, 255);
    let c = yuv_coeffs(frame);
    for row in 0..h {
        let y_row = &y_plane[row * y_stride..row * y_stride + w];
        let u_base = (row >> 1) * u_stride;
        let v_base = (row >> 1) * v_stride;
        let u_row = &u_plane[u_base..u_base + u_row_min];
        let v_row = &v_plane[v_base..v_base + v_row_min];
        let dst_row = &mut scratch[row * w * 4..(row + 1) * w * 4];
        for (col, &luma) in y_row.iter().enumerate() {
            let y = (f32::from(luma) - c.y_off) * c.y_scale;
            let cx = col >> 1;
            let cb = (f32::from(u_row[cx * u_ps]) - 128.0) * c.uv_scale;
            let cr = (f32::from(v_row[cx * v_ps]) - 128.0) * c.uv_scale;
            let px = col * 4;
            dst_row[px] = clamp_u8(y + c.cb_b * cb);
            dst_row[px + 1] = clamp_u8(y - c.cb_g * cb - c.cr_g * cr);
            dst_row[px + 2] = clamp_u8(y + c.cr_r * cr);
            dst_row[px + 3] = 255;
        }
    }
    Some(out_len)
}

/// Maps CPU planes of `lease` and invokes `sink` with validated `BGRA8`/`RGBA8` pixels (converting
/// `NV12`, `P010`, and `YUV420_888` into `scratch` with zero heap churn on steady-state dimensions).
pub fn with_decoded_cpu_frame<R>(
    lease: &ExternalFrameLease,
    scratch: &mut Vec<u8>,
    sink: impl FnOnce(DecodedCpuFrame<'_>) -> Option<R>,
) -> Option<R> {
    let frame = lease.frame();
    let w = usize::try_from(frame.width).ok()?;
    let h = usize::try_from(frame.height).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let guard = lease.map_cpu()?;
    match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 | FramePixelFormat::Rgba8 => {
            let plane = guard.plane(0)?;
            let stride = guard.plane_stride(0)? as usize;
            let min_row = w.checked_mul(4)?;
            if stride < min_row {
                return None;
            }
            let needed = stride.checked_mul(h - 1)?.checked_add(min_row)?;
            if plane.len() < needed {
                return None;
            }
            let copy_len = stride.checked_mul(h).map_or(plane.len(), |n| n.min(plane.len()));
            let layout = if frame.pixel_format_enum() == Some(FramePixelFormat::Bgra8) {
                CpuPixelLayout::Bgra8Premul
            } else {
                CpuPixelLayout::Rgba8Premul
            };
            sink(DecodedCpuFrame {
                width: frame.width,
                height: frame.height,
                stride,
                layout,
                bytes: &plane[..copy_len],
            })
        }
        FramePixelFormat::Nv12 => {
            let y_plane = guard.plane(0)?;
            let uv_plane = guard.plane(1)?;
            let y_stride = guard.plane_stride(0)? as usize;
            let uv_stride = guard.plane_stride(1)? as usize;
            let chroma_w = w.div_ceil(2);
            let chroma_h = h.div_ceil(2);
            if y_stride < w || uv_stride < chroma_w.checked_mul(2)? {
                return None;
            }
            let y_needed = y_stride.checked_mul(h - 1)?.checked_add(w)?;
            let uv_needed = uv_stride
                .checked_mul(chroma_h - 1)?
                .checked_add(chroma_w * 2)?;
            if y_plane.len() < y_needed || uv_plane.len() < uv_needed {
                return None;
            }
            let out_len = w.checked_mul(h)?.checked_mul(4)?;
            scratch.resize(out_len, 255);
            let c = yuv_coeffs(frame);
            for row in 0..h {
                let y_row = &y_plane[row * y_stride..row * y_stride + w];
                let uv_base = (row >> 1) * uv_stride;
                let uv_row = &uv_plane[uv_base..uv_base + chroma_w * 2];
                let dst_row = &mut scratch[row * w * 4..(row + 1) * w * 4];
                for (col, &luma) in y_row.iter().enumerate() {
                    let y = (f32::from(luma) - c.y_off) * c.y_scale;
                    let uv_i = (col >> 1) * 2;
                    let cb = (f32::from(uv_row[uv_i]) - 128.0) * c.uv_scale;
                    let cr = (f32::from(uv_row[uv_i + 1]) - 128.0) * c.uv_scale;
                    let px = col * 4;
                    dst_row[px] = clamp_u8(y + c.cb_b * cb);
                    dst_row[px + 1] = clamp_u8(y - c.cb_g * cb - c.cr_g * cr);
                    dst_row[px + 2] = clamp_u8(y + c.cr_r * cr);
                    dst_row[px + 3] = 255;
                }
            }
            sink(DecodedCpuFrame {
                width: frame.width,
                height: frame.height,
                stride: w * 4,
                layout: CpuPixelLayout::Bgra8Opaque,
                bytes: &scratch[..out_len],
            })
        }
        FramePixelFormat::P010 => {
            let out_len = decode_p010(frame, &guard, w, h, scratch)?;
            sink(DecodedCpuFrame {
                width: frame.width,
                height: frame.height,
                stride: w * 4,
                layout: CpuPixelLayout::Bgra8Opaque,
                bytes: &scratch[..out_len],
            })
        }
        FramePixelFormat::Yuv420_888 => {
            let out_len = decode_yuv420_888(frame, &guard, w, h, scratch)?;
            sink(DecodedCpuFrame {
                width: frame.width,
                height: frame.height,
                stride: w * 4,
                layout: CpuPixelLayout::Bgra8Opaque,
                bytes: &scratch[..out_len],
            })
        }
    }
}

#[inline]
fn unpremul_u8(c: u8, a: u8) -> u8 {
    if a == 255 {
        c
    } else if a == 0 {
        0
    } else {
        let v = (u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a);
        v.min(255) as u8
    }
}

#[inline]
fn decode_pixel_straight_rgba(px: &[u8], layout: CpuPixelLayout) -> [u8; 4] {
    match layout {
        CpuPixelLayout::Bgra8Opaque => [px[2], px[1], px[0], 255],
        CpuPixelLayout::Rgba8Premul => {
            let a = px[3];
            if a == 255 {
                [px[0], px[1], px[2], 255]
            } else {
                [unpremul_u8(px[0], a), unpremul_u8(px[1], a), unpremul_u8(px[2], a), a]
            }
        }
        CpuPixelLayout::Bgra8Premul => {
            let a = px[3];
            if a == 255 {
                [px[2], px[1], px[0], 255]
            } else {
                [unpremul_u8(px[2], a), unpremul_u8(px[1], a), unpremul_u8(px[0], a), a]
            }
        }
    }
}

/// Crops, rotates (`quarter_turns & 3` clockwise 90° steps), optionally mirrors horizontally,
/// swaps BGRA to RGBA, and demultiplies premultiplied alpha into tightly packed straight-alpha
/// RGBA8 bytes in `out` with zero steady-state heap allocations once `out` has capacity.
#[allow(clippy::too_many_arguments)]
pub fn extract_transformed_rgba8(
    frame: &DecodedCpuFrame<'_>,
    quarter_turns: u8,
    mirror_x: bool,
    win_x: u32,
    win_y: u32,
    win_w: u32,
    win_h: u32,
    out: &mut Vec<u8>,
) -> bool {
    let ow = win_w as usize;
    let oh = win_h as usize;
    let total = match ow.checked_mul(oh).and_then(|n| n.checked_mul(4)) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    let turns = quarter_turns & 3;
    let (ori_w, ori_h) = if turns & 1 == 1 {
        (frame.height, frame.width)
    } else {
        (frame.width, frame.height)
    };
    if ori_w == 0 || ori_h == 0 {
        return false;
    }

    out.clear();
    if out.capacity() < total {
        out.reserve(total - out.capacity());
    }

    if turns == 0 && !mirror_x && win_x + win_w <= frame.width && win_y + win_h <= frame.height {
        let row_bytes = ow * 4;
        let sx_bytes = (win_x as usize) * 4;
        for row in 0..oh {
            let off = ((win_y as usize) + row)
                .saturating_mul(frame.stride)
                .saturating_add(sx_bytes);
            let Some(slice) = frame.bytes.get(off..off + row_bytes) else {
                return false;
            };
            let (pxs, _) = slice.as_chunks::<4>();
            for px in pxs {
                out.extend_from_slice(&decode_pixel_straight_rgba(px, frame.layout));
            }
        }
        return true;
    }

    for dy in 0..win_h {
        let oy = (win_y + dy).min(ori_h - 1);
        for dx in 0..win_w {
            let mut ox = (win_x + dx).min(ori_w - 1);
            if mirror_x {
                ox = (ori_w - 1) - ox;
            }
            let (sx, sy) = match turns {
                1 => (oy, frame.height - 1 - ox),
                2 => (frame.width - 1 - ox, frame.height - 1 - oy),
                3 => (frame.width - 1 - oy, ox),
                _ => (ox, oy),
            };
            let off = (sy as usize)
                .saturating_mul(frame.stride)
                .saturating_add((sx as usize) * 4);
            let Some(px) = frame.bytes.get(off..off + 4) else {
                return false;
            };
            out.extend_from_slice(&decode_pixel_straight_rgba(px, frame.layout));
        }
    }
    true
}
