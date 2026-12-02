//! Platform-agnostic CPU pixel decoding for [`ExternalFrameLease`] (`BGRA8`, `RGBA8`, and
//! bi-planar `NV12` across Rec.601 / Rec.709 / BT.2020 full and video quantization ranges).

use super::{
    ExternalFrame, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
};

/// Pixel byte layout produced by [`with_decoded_cpu_frame`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuPixelLayout {
    Bgra8Premul = 0,
    Rgba8Premul = 1,
    Bgra8Opaque = 2,
}

/// Decoded CPU pixel view borrowing either a mapped frame plane or caller-owned scratch buffer.
pub struct DecodedCpuFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub layout: CpuPixelLayout,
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
fn yuv_coeffs(frame: &ExternalFrame) -> YuvCoeffs {
    let full = matches!(frame.color_range_enum(), Some(FrameColorRange::Full));
    let (y_off, y_scale, uv_scale) = if full {
        (0.0, 1.0, 1.0)
    } else {
        (16.0, 255.0 / 219.0, 255.0 / 224.0)
    };
    let (cr_r, cb_g, cr_g, cb_b) = match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601)
    {
        FrameColorSpace::Rec709 => (1.5748, 0.187_324, 0.468_124, 1.8556),
        FrameColorSpace::Bt2020 => (1.4746, 0.164_553, 0.571_353, 1.8814),
        FrameColorSpace::Rec601
        | FrameColorSpace::Unspecified
        | FrameColorSpace::Srgb
        | FrameColorSpace::DisplayP3 => (1.402, 0.344_136, 0.714_136, 1.772),
    };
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

/// Maps CPU planes of `lease` and invokes `sink` with validated `BGRA8`/`RGBA8` pixels (converting
/// `NV12` into `nv12_scratch` with zero heap churn on steady-state dimensions).
pub fn with_decoded_cpu_frame<R>(
    lease: &ExternalFrameLease,
    nv12_scratch: &mut Vec<u8>,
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
            nv12_scratch.resize(out_len, 255);
            let c = yuv_coeffs(frame);
            for row in 0..h {
                let y_row = &y_plane[row * y_stride..row * y_stride + w];
                let uv_base = (row >> 1) * uv_stride;
                let uv_row = &uv_plane[uv_base..uv_base + chroma_w * 2];
                let dst_row = &mut nv12_scratch[row * w * 4..(row + 1) * w * 4];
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
                bytes: &nv12_scratch[..out_len],
            })
        }
        FramePixelFormat::P010 | FramePixelFormat::Yuv420_888 => None,
    }
}
