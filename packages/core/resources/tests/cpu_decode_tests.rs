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
                    assert_eq!(f.layout, CpuPixelLayout::Bgra8Opaque);
                    assert_eq!(f.width, 8);
                    assert_eq!(f.height, 6);
                    assert_eq!(f.stride, 32);
                    // BGRA8 byte order: [b, g, r, a]
                    Some([f.bytes[2], f.bytes[1], f.bytes[0], f.bytes[3]])
                })
                .expect("decoded P010");
                assert_eq!(px[3], 255);
                assert!(
                    px[0].abs_diff(r) <= 2 && px[1].abs_diff(g) <= 2 && px[2].abs_diff(b) <= 2,
                    "P010 {cs:?}/{range:?}: got RGB {px:?} expected ({r},{g},{b})"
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
                assert_eq!(f.layout, CpuPixelLayout::Bgra8Opaque);
                Some([f.bytes[2], f.bytes[1], f.bytes[0], f.bytes[3]])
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
            Some([f.bytes[2], f.bytes[1], f.bytes[0], f.bytes[3]])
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
            assert_eq!(f.layout, CpuPixelLayout::Bgra8Opaque);
            let last = ((h * w - 1) * 4) as usize;
            // BGRA8 order: [b, g, r, 255]
            assert!(f.bytes[last].abs_diff(77) <= 3);
            assert!(f.bytes[last + 1].abs_diff(51) <= 3);
            assert!(f.bytes[last + 2].abs_diff(217) <= 3);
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

#[test]
fn p010_linear_transfer_and_video_range_out_of_gamut_clamping() {
    let mut scratch = Vec::new();
    // Linear 0.214 encodes to ~0.50 sRGB (~127); 0.0 -> 0; 1.0 -> 255.
    let mid = make_p010_solid_lease(
        4, 4, 0, 0, (0.214, 0.0, 1.0), FrameColorSpace::Rec709, FrameColorRange::Full, FrameTransfer::Linear,
    );
    let rgb = with_decoded_cpu_frame(&mid, &mut scratch, |f| {
        assert_eq!(f.layout, CpuPixelLayout::Bgra8Opaque);
        Some([f.bytes[2], f.bytes[1], f.bytes[0], f.bytes[3]])
    })
    .expect("linear P010");
    assert_eq!(rgb[3], 255);
    assert!(rgb[0].abs_diff(127) <= 3, "linear 0.214 -> sRGB ~127, got {rgb:?}");
    assert!(rgb[1] <= 2, "linear 0.0 -> 0, got {rgb:?}");
    assert!(rgb[2] >= 253, "linear 1.0 -> 255, got {rgb:?}");

    // Footroom (y10=0) and headroom (y10=1023, cb/cr=0 or 1023) in Video range must clamp cleanly.
    for (y10, cb10, cr10, exp_r, exp_g, exp_b) in [
        (0u16, 512u16, 512u16, 0u8, 0u8, 0u8),
        (1023, 512, 512, 255, 255, 255),
        (1023, 0, 1023, 255, 220, 5),
        (0, 0, 1023, 196, 0, 0),
    ] {
        let mut buf = vec![0u8; 2 * 2 * 2 + 4];
        for i in 0..4 {
            buf[i * 2..i * 2 + 2].copy_from_slice(&(y10 << 6).to_le_bytes());
        }
        buf[8..10].copy_from_slice(&(cb10 << 6).to_le_bytes());
        buf[10..12].copy_from_slice(&(cr10 << 6).to_le_bytes());
        let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NveFramePlane { offset: 0, stride_bytes: 4, pixel_stride: 2, _pad: 0 };
        planes[1] = NveFramePlane { offset: 8, stride_bytes: 4, pixel_stride: 4, _pad: 0 };
        let lease = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: 2, height: 2, pixel_format: FramePixelFormat::P010,
                color_space: FrameColorSpace::Bt2020, transfer: FrameTransfer::Srgb,
                color_range: FrameColorRange::Video, rotation_deg: 0, mirrored: false,
                source_id: 3, timestamp_ns: 3, frame_seq: 3, planes,
            },
            buf.into_boxed_slice(),
        )
        .expect("footroom/headroom P010");
        let px = with_decoded_cpu_frame(&lease, &mut scratch, |f| {
            Some([f.bytes[2], f.bytes[1], f.bytes[0], f.bytes[3]])
        })
        .expect("clamped P010");
        assert_eq!(px, [exp_r, exp_g, exp_b, 255]);
    }
}

#[test]
fn decode_rejects_short_strides_and_honors_mapped_pixel_stride_override() {
    struct CustomMap {
        planes: Vec<Vec<u8>>,
        strides: Vec<u32>,
        pixel_strides: Vec<u16>,
    }
    unsafe extern "C" fn noop(_: *mut c_void) {}
    unsafe extern "C" fn custom_map(
        ctx: *mut c_void,
        out_planes: *mut NveMappedPlane,
        max: u32,
        out_count: *mut u32,
    ) -> bool {
        // SAFETY: `ctx` points to live `CustomMap`.
        let m = unsafe { &*(ctx as *const CustomMap) };
        let n = (m.planes.len() as u32).min(max);
        for i in 0..n as usize {
            // SAFETY: caller provides `out_planes` with capacity `>= n`.
            unsafe {
                *out_planes.add(i) = NveMappedPlane {
                    data: m.planes[i].as_ptr(),
                    len: m.planes[i].len(),
                    stride_bytes: m.strides[i],
                    pixel_stride: m.pixel_strides[i],
                    _pad: 0,
                };
            }
        }
        // SAFETY: `out_count` is valid.
        unsafe { *out_count = n };
        true
    }
    let make_raw = |fmt: FramePixelFormat, w: u32, h: u32, ctx: &CustomMap, desc_planes: [NveFramePlane; NVE_VIDEO_FRAME_MAX_PLANES]| {
        let raw = NveVideoFrame {
            version: NVE_VIDEO_FRAME_VERSION, plane_count: fmt.plane_count(),
            pixel_format: fmt as u8, color_space: FrameColorSpace::Rec601 as u8,
            transfer: FrameTransfer::Srgb as u8, color_range: FrameColorRange::Full as u8,
            flags: NVE_FRAME_FLAG_CPU_MAPPABLE, _pad0: 0, width: w, height: h,
            rotation_deg: 0, _pad1: 0, source_id: 4, timestamp_ns: 0, frame_seq: 1,
            planes: desc_planes, backing_kind: FrameBackingKind::CpuBuffer as u8,
            _pad2: [0; 3], raw_handle: 0, aux_handle: 0,
            lease_ctx: (ctx as *const CustomMap).cast_mut().cast(),
            retain_fn: Some(noop), release_fn: Some(noop),
            map_cpu_fn: Some(custom_map), unmap_cpu_fn: Some(noop),
            _reserved_ptr: std::ptr::null_mut(),
        };
        // SAFETY: `ctx` outlives the returned lease in this test scope.
        unsafe { ExternalFrameLease::from_raw_owned(raw) }.expect("valid descriptor")
    };
    let mut scratch = Vec::new();

    // 1. P010 stride < min_row (`y_stride = 6` for `w = 4`, needs 8 bytes).
    let short_p010 = CustomMap {
        planes: vec![vec![0u8; 64], vec![0u8; 64]],
        strides: vec![6, 8],
        pixel_strides: vec![2, 4],
    };
    let mut p010_desc = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    p010_desc[0] = NveFramePlane { offset: 0, stride_bytes: 8, pixel_stride: 2, _pad: 0 };
    p010_desc[1] = NveFramePlane { offset: 0, stride_bytes: 8, pixel_stride: 4, _pad: 0 };
    let lease_short_p010 = make_raw(FramePixelFormat::P010, 4, 4, &short_p010, p010_desc);
    assert!(with_decoded_cpu_frame(&lease_short_p010, &mut scratch, |f| Some(f.bytes.len())).is_none());

    // 2. YUV420_888 `u_row_min > u_stride`: `w=4` -> `chroma_w=2`, `u_pixel_stride=2` needs `u_row_min=3`,
    //    but mapped `u_stride=2` -> must reject cleanly.
    let short_u = CustomMap {
        planes: vec![vec![128u8; 32], vec![128u8; 16], vec![128u8; 16]],
        strides: vec![4, 2, 4],
        pixel_strides: vec![1, 2, 1],
    };
    let mut yuv_desc = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    yuv_desc[0] = NveFramePlane { offset: 0, stride_bytes: 4, pixel_stride: 1, _pad: 0 };
    yuv_desc[1] = NveFramePlane { offset: 0, stride_bytes: 4, pixel_stride: 1, _pad: 0 };
    yuv_desc[2] = NveFramePlane { offset: 0, stride_bytes: 4, pixel_stride: 1, _pad: 0 };
    let lease_short_u = make_raw(FramePixelFormat::Yuv420_888, 4, 4, &short_u, yuv_desc);
    assert!(with_decoded_cpu_frame(&lease_short_u, &mut scratch, |f| Some(f.bytes.len())).is_none());

    // 3. Mapped `pixel_stride` override: descriptor says `pixel_stride = 1`, while `map_cpu` supplies
    //    semi-planar interleaved `pixel_stride = 2` with sentinel bytes in the skipped odd lanes.
    let override_map = CustomMap {
        planes: vec![
            vec![128u8; 4 * 2],                  // Y = 128 across 4x2
            vec![128, 0, 128, 0, 128, 0, 128, 0], // U = 128 at even indices, 0 sentinel at odd
            vec![200, 0, 200, 0, 200, 0, 200, 0], // V = 200 at even indices, 0 sentinel at odd
        ],
        strides: vec![4, 4, 4],
        pixel_strides: vec![1, 2, 2],
    };
    let lease_override = make_raw(FramePixelFormat::Yuv420_888, 4, 2, &override_map, yuv_desc);
    let (px0, px2) = with_decoded_cpu_frame(&lease_override, &mut scratch, |f| {
        // Check col=0 and col=2 (second chroma sample cx=1 must read index 2, NOT sentinel index 1!).
        Some(([f.bytes[2], f.bytes[1], f.bytes[0]], [f.bytes[10], f.bytes[9], f.bytes[8]]))
    })
    .expect("mapped pixel_stride override");
    assert_eq!(px0, px2, "cx=1 must step by mapped pixel_stride=2, not descriptor pixel_stride=1");
    assert!(px2[0] > 210, "high Cr=200 must produce reddish pixel, got {px2:?}");
}
