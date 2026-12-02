//! Unit, colorimetry, HDR HLG/PQ soft tone-mapping, odd-dimension, OOB, and 0-alloc
//! (`CountingAlloc`) tests for `nve_resources::external_frame::with_decoded_cpu_frame`
//! (`P010` and `Yuv420_888`).

use std::ffi::c_void;

use nve_resources::external_frame::{
    with_decoded_cpu_frame, CpuFrameDesc, CpuPixelLayout, ExternalFrameLease, FrameBackingKind,
    FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer, NveFramePlane,
    NveMappedPlane, NveVideoFrame, NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_VIDEO_FRAME_MAX_PLANES,
    NVE_VIDEO_FRAME_VERSION,
};
use nve_test_support::count_allocs;

nve_test_support::install_counting_allocator!();

fn rgb_to_ycbcr_norm(r: f32, g: f32, b: f32, cs: FrameColorSpace) -> (f32, f32, f32) {
    let (kr, kb) = match cs {
        FrameColorSpace::Rec709 => (0.2126, 0.0722),
        FrameColorSpace::Bt2020 => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let kg = 1.0 - kr - kb;
    let y = kr * r + kg * g + kb * b;
    let cb = (b - y) / (2.0 * (1.0 - kb));
    let cr = (r - y) / (2.0 * (1.0 - kr));
    (y, cb, cr)
}

fn encode_p010_sample(
    r: f32,
    g: f32,
    b: f32,
    cs: FrameColorSpace,
    range: FrameColorRange,
) -> (u16, u16, u16) {
    let (y, cb, cr) = rgb_to_ycbcr_norm(r, g, b, cs);
    let (y10, cb10, cr10) = if range == FrameColorRange::Full {
        (
            (y * 1023.0).round().clamp(0.0, 1023.0) as u16,
            (512.0 + cb * 1023.0).round().clamp(0.0, 1023.0) as u16,
            (512.0 + cr * 1023.0).round().clamp(0.0, 1023.0) as u16,
        )
    } else {
        (
            (64.0 + y * 876.0).round().clamp(64.0, 940.0) as u16,
            (512.0 + cb * 896.0).round().clamp(64.0, 960.0) as u16,
            (512.0 + cr * 896.0).round().clamp(64.0, 960.0) as u16,
        )
    };
    (y10 << 6, cb10 << 6, cr10 << 6)
}

#[allow(clippy::too_many_arguments)]
fn make_p010_solid_lease(
    w: u32,
    h: u32,
    y_pad: u32,
    uv_pad: u32,
    rgb: (f32, f32, f32),
    cs: FrameColorSpace,
    range: FrameColorRange,
    transfer: FrameTransfer,
) -> ExternalFrameLease {
    let y_stride = w * 2 + y_pad;
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let uv_stride = cw * 4 + uv_pad;
    let y_len = (y_stride * h) as usize;
    let uv_len = (uv_stride * ch) as usize;
    let mut data = vec![0x55u8; y_len + uv_len];
    let (y16, cb16, cr16) = encode_p010_sample(rgb.0, rgb.1, rgb.2, cs, range);
    for row in 0..h as usize {
        for col in 0..w as usize {
            let off = row * y_stride as usize + col * 2;
            data[off..off + 2].copy_from_slice(&y16.to_le_bytes());
        }
    }
    for row in 0..ch as usize {
        for col in 0..cw as usize {
            let off = y_len + row * uv_stride as usize + col * 4;
            data[off..off + 2].copy_from_slice(&cb16.to_le_bytes());
            data[off + 2..off + 4].copy_from_slice(&cr16.to_le_bytes());
        }
    }
    let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NveFramePlane { offset: 0, stride_bytes: y_stride, pixel_stride: 2, _pad: 0 };
    planes[1] = NveFramePlane { offset: y_len as u32, stride_bytes: uv_stride, pixel_stride: 4, _pad: 0 };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::P010,
            color_space: cs,
            transfer,
            color_range: range,
            rotation_deg: 0,
            mirrored: false,
            source_id: 1,
            timestamp_ns: 1,
            frame_seq: 1,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid P010 lease")
}

#[allow(clippy::too_many_arguments)]
fn make_yuv420_solid_lease(
    w: u32,
    h: u32,
    u_pixel_stride: u16,
    v_pixel_stride: u16,
    y_pad: u32,
    u_pad: u32,
    v_pad: u32,
    rgb: (u8, u8, u8),
    cs: FrameColorSpace,
    range: FrameColorRange,
) -> ExternalFrameLease {
    let (y_n, cb_n, cr_n) = rgb_to_ycbcr_norm(
        f32::from(rgb.0) / 255.0,
        f32::from(rgb.1) / 255.0,
        f32::from(rgb.2) / 255.0,
        cs,
    );
    let (y8, cb8, cr8) = if range == FrameColorRange::Full {
        (
            (y_n * 255.0).round().clamp(0.0, 255.0) as u8,
            (128.0 + cb_n * 255.0).round().clamp(0.0, 255.0) as u8,
            (128.0 + cr_n * 255.0).round().clamp(0.0, 255.0) as u8,
        )
    } else {
        (
            (16.0 + y_n * 219.0).round().clamp(16.0, 235.0) as u8,
            (128.0 + cb_n * 224.0).round().clamp(16.0, 240.0) as u8,
            (128.0 + cr_n * 224.0).round().clamp(16.0, 240.0) as u8,
        )
    };
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let y_stride = w + y_pad;
    let u_stride = (cw - 1) * u32::from(u_pixel_stride) + 1 + u_pad;
    let v_stride = (cw - 1) * u32::from(v_pixel_stride) + 1 + v_pad;
    let y_len = (y_stride * h) as usize;
    let u_len = (u_stride * ch) as usize;
    let v_len = (v_stride * ch) as usize;
    let mut data = vec![0xEEu8; y_len + u_len + v_len];
    for row in 0..h as usize {
        for col in 0..w as usize {
            data[row * y_stride as usize + col] = y8;
        }
    }
    for row in 0..ch as usize {
        for col in 0..cw as usize {
            data[y_len + row * u_stride as usize + col * usize::from(u_pixel_stride)] = cb8;
            data[y_len + u_len + row * v_stride as usize + col * usize::from(v_pixel_stride)] = cr8;
        }
    }
    let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NveFramePlane { offset: 0, stride_bytes: y_stride, pixel_stride: 1, _pad: 0 };
    planes[1] = NveFramePlane {
        offset: y_len as u32,
        stride_bytes: u_stride,
        pixel_stride: u_pixel_stride,
        _pad: 0,
    };
    planes[2] = NveFramePlane {
        offset: (y_len + u_len) as u32,
        stride_bytes: v_stride,
        pixel_stride: v_pixel_stride,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Yuv420_888,
            color_space: cs,
            transfer: FrameTransfer::Srgb,
            color_range: range,
            rotation_deg: 0,
            mirrored: false,
            source_id: 2,
            timestamp_ns: 2,
            frame_seq: 2,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid YUV420_888 lease")
}

#[test]
fn p010_decodes_rec601_rec709_bt2020_video_and_full_with_zero_alloc_reuse() {
    let mut scratch = Vec::new();
    let test_colors = [(220u8, 40u8, 45u8), (35, 200, 50), (40, 70, 225), (235, 235, 235)];

    for cs in [FrameColorSpace::Rec601, FrameColorSpace::Rec709, FrameColorSpace::Bt2020] {
        for range in [FrameColorRange::Video, FrameColorRange::Full] {
            for &(r, g, b) in &test_colors {
                let lease = make_p010_solid_lease(
                    8,
                    6,
                    4,
                    8,
                    (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0),
                    cs,
                    range,
                    FrameTransfer::Srgb,
                );
                let px = with_decoded_cpu_frame(&lease, &mut scratch, |f| {
                    assert_eq!(f.layout, CpuPixelLayout::Rgba8Opaque);
                    assert_eq!(f.width, 8);
                    assert_eq!(f.height, 6);
                    assert_eq!(f.stride, 32);
                    Some([f.bytes[0], f.bytes[1], f.bytes[2], f.bytes[3]])
                })
                .expect("decoded P010");
                assert_eq!(px[3], 255);
                assert!(
                    px[0].abs_diff(r) <= 2 && px[1].abs_diff(g) <= 2 && px[2].abs_diff(b) <= 2,
                    "P010 {cs:?}/{range:?}: got {px:?} expected ({r},{g},{b})"
                );
            }
        }
    }

    // Warm steady-state reuse must allocate 0 bytes.
    let steady = make_p010_solid_lease(
        8, 6, 4, 8, (0.5, 0.25, 0.75), FrameColorSpace::Bt2020, FrameColorRange::Video, FrameTransfer::Srgb,
    );
    let (ok, allocs) = count_allocs(|| {
        with_decoded_cpu_frame(&steady, &mut scratch, |f| Some(f.bytes.len())).is_some()
    });
    assert!(ok);
    assert_eq!(allocs, 0, "P010 steady-state decode must allocate 0 bytes");
}

#[test]
fn p010_hlg_and_pq_soft_tonemap_is_monotonic_finite_and_hue_preserving() {
    let mut scratch = Vec::new();
    for transfer in [FrameTransfer::Pq, FrameTransfer::Hlg] {
        let mut prev_luma = 0u8;
        for step in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let lease = make_p010_solid_lease(
                4, 4, 0, 0, (step, step, step), FrameColorSpace::Bt2020, FrameColorRange::Video, transfer,
            );
            let px = with_decoded_cpu_frame(&lease, &mut scratch, |f| {
                assert_eq!(f.layout, CpuPixelLayout::Rgba8Opaque);
                Some([f.bytes[0], f.bytes[1], f.bytes[2], f.bytes[3]])
            })
            .expect("decoded HDR P010");
            assert_eq!(px[3], 255);
            if step == 0.0 {
                assert!(px[0] <= 2, "{transfer:?} black must map near 0, got {px:?}");
            }
            assert!(
                px[0] >= prev_luma,
                "{transfer:?} must be monotonic: step={step} got {} < prev {}",
                px[0],
                prev_luma
            );
            prev_luma = px[0];
        }
        assert!(prev_luma >= 245, "{transfer:?} peak white should approach 255, got {prev_luma}");

        // Saturated red stays red-dominant (hue-preserving max-RGB tone-map).
        let red = make_p010_solid_lease(
            4, 4, 0, 0, (0.75, 0.05, 0.05), FrameColorSpace::Bt2020, FrameColorRange::Video, transfer,
        );
        let px = with_decoded_cpu_frame(&red, &mut scratch, |f| {
            Some([f.bytes[0], f.bytes[1], f.bytes[2], f.bytes[3]])
        })
        .expect("decoded red HDR P010");
        assert!(px[0] > 140 && px[0] > px[1] + 80 && px[0] > px[2] + 80, "{transfer:?} red={px:?}");
    }
}

#[test]
fn p010_and_yuv420_888_odd_dimensions_1x1_3x3_and_independent_strides() {
    let mut scratch = Vec::new();
    for &(w, h) in &[(1u32, 1u32), (3u32, 3u32), (5u32, 7u32)] {
        let p010 = make_p010_solid_lease(
            w, h, 2, 4, (0.85, 0.20, 0.30), FrameColorSpace::Rec709, FrameColorRange::Full, FrameTransfer::Srgb,
        );
        let p010_len = with_decoded_cpu_frame(&p010, &mut scratch, |f| {
            assert_eq!(f.layout, CpuPixelLayout::Rgba8Opaque);
            let last = ((h * w - 1) * 4) as usize;
            assert!(f.bytes[last].abs_diff(217) <= 3);
            assert!(f.bytes[last + 1].abs_diff(51) <= 3);
            assert!(f.bytes[last + 2].abs_diff(77) <= 3);
            assert_eq!(f.bytes[last + 3], 255);
            Some(f.bytes.len())
        })
        .expect("odd P010");
        assert_eq!(p010_len, (w * h * 4) as usize);

        // Both planar (pixel_stride 1) and semi-planar (pixel_stride 2) with distinct U/V strides.
        for (u_ps, v_ps) in [(1u16, 1u16), (2, 2), (1, 2)] {
            let yuv = make_yuv420_solid_lease(
                w, h, u_ps, v_ps, 3, 5, 7, (45, 195, 70), FrameColorSpace::Rec709, FrameColorRange::Video,
            );
            let yuv_len = with_decoded_cpu_frame(&yuv, &mut scratch, |f| {
                assert_eq!(f.layout, CpuPixelLayout::Bgra8Opaque);
                let last = ((h * w - 1) * 4) as usize;
                // BGRA order: [b, g, r, 255]
                assert!(f.bytes[last].abs_diff(70) <= 4);
                assert!(f.bytes[last + 1].abs_diff(195) <= 4);
                assert!(f.bytes[last + 2].abs_diff(45) <= 4);
                assert_eq!(f.bytes[last + 3], 255);
                Some(f.bytes.len())
            })
            .expect("odd YUV420_888");
            assert_eq!(yuv_len, (w * h * 4) as usize);
        }
    }

    // Zero-alloc steady-state verification for YUV420_888.
    let yuv_steady = make_yuv420_solid_lease(
        5, 7, 2, 2, 3, 5, 7, (200, 100, 50), FrameColorSpace::Bt2020, FrameColorRange::Full,
    );
    let (ok, allocs) = count_allocs(|| {
        with_decoded_cpu_frame(&yuv_steady, &mut scratch, |f| Some(f.bytes.len())).is_some()
    });
    assert!(ok);
    assert_eq!(allocs, 0, "YUV420_888 steady-state decode must allocate 0 bytes");
}

#[test]
fn p010_and_yuv420_888_reject_truncated_mapped_planes_without_oob() {
    struct ShortMap {
        fmt: FramePixelFormat,
        buf: [u8; 4],
    }
    unsafe extern "C" fn noop(_: *mut c_void) {}
    unsafe extern "C" fn short_map(
        ctx: *mut c_void,
        out_planes: *mut NveMappedPlane,
        _max: u32,
        out_count: *mut u32,
    ) -> bool {
        // SAFETY: `ctx` points to live `ShortMap`.
        let m = unsafe { &*(ctx as *const ShortMap) };
        let count = u32::from(m.fmt.plane_count());
        for i in 0..count as usize {
            // SAFETY: `out_planes` has capacity 3.
            unsafe {
                *out_planes.add(i) = NveMappedPlane {
                    data: m.buf.as_ptr(),
                    len: 2, // intentionally too short for 4x4 planes
                    stride_bytes: 16,
                    pixel_stride: if m.fmt == FramePixelFormat::P010 { 2 } else { 1 },
                    _pad: 0,
                };
            }
        }
        // SAFETY: `out_count` is valid.
        unsafe { *out_count = count };
        true
    }

    let mut scratch = Vec::new();
    for fmt in [FramePixelFormat::P010, FramePixelFormat::Yuv420_888] {
        let ctx_val = ShortMap { fmt, buf: [0u8; 4] };
        let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
        for (i, p) in planes.iter_mut().enumerate().take(usize::from(fmt.plane_count())) {
            *p = NveFramePlane {
                offset: 0,
                stride_bytes: 16,
                pixel_stride: if fmt == FramePixelFormat::P010 {
                    if i == 0 { 2 } else { 4 }
                } else {
                    1
                },
                _pad: 0,
            };
        }
        let raw = NveVideoFrame {
            version: NVE_VIDEO_FRAME_VERSION,
            plane_count: fmt.plane_count(),
            pixel_format: fmt as u8,
            color_space: FrameColorSpace::Rec709 as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Video as u8,
            flags: NVE_FRAME_FLAG_CPU_MAPPABLE,
            _pad0: 0,
            width: 4,
            height: 4,
            rotation_deg: 0,
            _pad1: 0,
            source_id: 1,
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
            backing_kind: FrameBackingKind::CpuBuffer as u8,
            _pad2: [0; 3],
            raw_handle: 0,
            aux_handle: 0,
            lease_ctx: (&ctx_val as *const ShortMap).cast_mut().cast(),
            retain_fn: Some(noop),
            release_fn: Some(noop),
            map_cpu_fn: Some(short_map),
            unmap_cpu_fn: Some(noop),
            _reserved_ptr: std::ptr::null_mut(),
        };
        // SAFETY: `ctx_val` outlives `lease`.
        let lease = unsafe { ExternalFrameLease::from_raw_owned(raw) }.expect("valid descriptor");
        let decoded = with_decoded_cpu_frame(&lease, &mut scratch, |f| Some(f.bytes.len()));
        assert!(decoded.is_none(), "{fmt:?} with truncated mapped planes must return None cleanly");
    }
}
