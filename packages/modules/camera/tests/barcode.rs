//! Pure-Rust QR decoder, frame luma extraction, throttle, and C ABI unit tests.

use nativeview_camera::{
    normalize_barcode_throttle_ms, truncate_barcode_value, BarcodeFormat, BarcodeThrottle,
    DEFAULT_BARCODE_THROTTLE_MS, MAX_BARCODE_VALUE_BYTES,
};

#[cfg(not(target_arch = "wasm32"))]
mod native_decode {
    use nativeview_abi::NvModStatus;
    use nativeview_camera::barcode::{
        nv_camera_barcode_wire_free, nv_camera_decode_qr_luma_wire,
    };
    use nativeview_camera::{
        decode_frame_qr, decode_qr_luma, BarcodeDetected, BarcodeFormat, CpuFrameDesc,
        FrameColorRange, FrameColorSpace, FrameLease, FramePixelFormat, FrameTransfer,
        NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
    };
    use nativeview_host_services::{ByteReader, NvDecode};

    fn render_qr_luma(payload: &str, scale: usize, quiet_zone: usize) -> (u32, u32, Vec<u8>) {
        use qrcodegen::{QrCode, QrCodeEcc};
        let qr = QrCode::encode_text(payload, QrCodeEcc::Medium).expect("encode QR");
        let modules = qr.size() as usize;
        let dim = (modules + quiet_zone * 2) * scale;
        let mut buf = vec![255u8; dim * dim];
        for my in 0..modules {
            for mx in 0..modules {
                if qr.get_module(mx as i32, my as i32) {
                    for dy in 0..scale {
                        let py = (my + quiet_zone) * scale + dy;
                        let row = py * dim + (mx + quiet_zone) * scale;
                        buf[row..row + scale].fill(0u8);
                    }
                }
            }
        }
        (dim as u32, dim as u32, buf)
    }

    fn make_cpu_frame(
        w: u32,
        h: u32,
        pixel_format: FramePixelFormat,
        planes: [NvFramePlane; NV_VIDEO_FRAME_MAX_PLANES],
        buf: Vec<u8>,
    ) -> FrameLease {
        FrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: w,
                height: h,
                pixel_format,
                color_space: FrameColorSpace::Srgb,
                color_range: FrameColorRange::Full,
                transfer: FrameTransfer::Srgb,
                timestamp_ns: 1,
                rotation_deg: 0,
                mirrored: false,
                source_id: 1,
                frame_seq: 1,
                planes,
            },
            buf.into_boxed_slice(),
        )
        .unwrap()
    }

    #[test]
    fn decode_qr_luma_recovers_exact_pair_and_docs_urls() {
        for payload in [
            "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc",
            "https://nativeview.org/docs/modules/camera",
        ] {
            let (w, h, luma) = render_qr_luma(payload, 6, 4);
            let decoded = decode_qr_luma(w, h, w, &luma);
            assert_eq!(decoded.len(), 1, "expected 1 QR code for {payload}");
            let d = &decoded[0];
            assert_eq!(d.format, BarcodeFormat::Qr);
            assert_eq!(d.value, payload);
            assert!((0.0..=1.0).contains(&d.x));
            assert!((0.0..=1.0).contains(&d.y));
            assert!(d.width > 0.3 && d.width <= 1.0, "width={}", d.width);
            assert!(d.height > 0.3 && d.height <= 1.0, "height={}", d.height);
            assert!(d.x + d.width <= 1.0 + 1e-5);
            assert!(d.y + d.height <= 1.0 + 1e-5);
        }
    }

    #[test]
    fn decode_qr_luma_handles_padded_stride_and_invalid_inputs() {
        let payload = "https://nativeview.org/docs/modules/camera";
        let (w, h, tight) = render_qr_luma(payload, 4, 4);
        let stride = w + 17;
        let mut padded = vec![128u8; (h * stride) as usize];
        for y in 0..h as usize {
            let dst = y * (stride as usize);
            let src = y * (w as usize);
            padded[dst..dst + (w as usize)].copy_from_slice(&tight[src..src + (w as usize)]);
        }
        let decoded = decode_qr_luma(w, h, stride, &padded);
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].value, payload);

        assert!(decode_qr_luma(0, h, stride, &padded).is_empty());
        assert!(decode_qr_luma(w, 0, stride, &padded).is_empty());
        assert!(decode_qr_luma(w, h, w - 1, &tight).is_empty());
        assert!(decode_qr_luma(w, h, w, &tight[..10]).is_empty());
    }

    #[test]
    fn decode_frame_qr_supports_nv12_p010_bgra8_and_rgba8() {
        let payload = "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc";
        let (w, h, luma) = render_qr_luma(payload, 4, 4);
        let mut scratch = Vec::new();

        // 1. NV12 (zero-copy Y plane)
        let y_len = (w as usize) * (h as usize);
        let uv_len = ((w as usize) * ((h as usize).div_ceil(2))).max(2);
        let mut nv12_buf = vec![128u8; y_len + uv_len];
        nv12_buf[..y_len].copy_from_slice(&luma);
        let mut nv12_planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        nv12_planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
        nv12_planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: w, pixel_stride: 2, _pad: 0 };
        let nv12 = make_cpu_frame(w, h, FramePixelFormat::Nv12, nv12_planes, nv12_buf);
        assert_eq!(decode_frame_qr(&nv12, &mut scratch)[0].value, payload);

        // 2. BGRA8 & 3. RGBA8
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for &y in &luma {
            bgra.extend_from_slice(&[y, y, y, 255]);
            rgba.extend_from_slice(&[y, y, y, 255]);
        }
        let mut rgb_planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        rgb_planes[0] = NvFramePlane { offset: 0, stride_bytes: w * 4, pixel_stride: 4, _pad: 0 };
        let bgra_lease = make_cpu_frame(w, h, FramePixelFormat::Bgra8, rgb_planes, bgra);
        assert_eq!(decode_frame_qr(&bgra_lease, &mut scratch)[0].value, payload);
        let rgba_lease = make_cpu_frame(w, h, FramePixelFormat::Rgba8, rgb_planes, rgba);
        assert_eq!(decode_frame_qr(&rgba_lease, &mut scratch)[0].value, payload);

        // 4. P010 (16-bit LE samples, upper 8 bits in odd byte)
        let p010_y_len = (w as usize) * (h as usize) * 2;
        let p010_uv_len = ((w as usize) * 2) * ((h as usize).div_ceil(2));
        let mut p010_buf = vec![0u8; p010_y_len + p010_uv_len];
        for (i, &y) in luma.iter().enumerate() {
            p010_buf[i * 2 + 1] = y;
        }
        let mut p010_planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        p010_planes[0] = NvFramePlane { offset: 0, stride_bytes: w * 2, pixel_stride: 2, _pad: 0 };
        p010_planes[1] = NvFramePlane { offset: p010_y_len as u32, stride_bytes: w * 2, pixel_stride: 4, _pad: 0 };
        let p010_lease = make_cpu_frame(w, h, FramePixelFormat::P010, p010_planes, p010_buf);
        assert_eq!(decode_frame_qr(&p010_lease, &mut scratch)[0].value, payload);

        // 5. Strided Yuv420_888 (pixel_stride == 2 on Y plane)
        let y_stride = w * 2 + 8;
        let yuv_y_len = (y_stride as usize) * (h as usize);
        let c_len = ((w as usize).div_ceil(2) * (h as usize).div_ceil(2)).max(1);
        let mut yuv_buf = vec![0x7Fu8; yuv_y_len + c_len * 2];
        for row in 0..h as usize {
            for col in 0..w as usize {
                yuv_buf[row * (y_stride as usize) + col * 2] = luma[row * (w as usize) + col];
            }
        }
        let mut yuv_planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        yuv_planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride, pixel_stride: 2, _pad: 0 };
        yuv_planes[1] = NvFramePlane { offset: yuv_y_len as u32, stride_bytes: w.div_ceil(2), pixel_stride: 1, _pad: 0 };
        yuv_planes[2] = NvFramePlane { offset: (yuv_y_len + c_len) as u32, stride_bytes: w.div_ceil(2), pixel_stride: 1, _pad: 0 };
        let yuv_lease = make_cpu_frame(w, h, FramePixelFormat::Yuv420_888, yuv_planes, yuv_buf);
        assert_eq!(decode_frame_qr(&yuv_lease, &mut scratch)[0].value, payload);
    }

    #[test]
    fn c_abi_decode_qr_luma_wire_roundtrip_and_invalid_args() {
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 99;
        let rc_bad = unsafe {
            nv_camera_decode_qr_luma_wire(
                1, 4, 4, 4, std::ptr::null(), 0, std::ptr::null_mut(), &mut out_len,
            )
        };
        assert_eq!(rc_bad, NvModStatus::InvalidArg.as_i32());

        let rc_empty = unsafe {
            nv_camera_decode_qr_luma_wire(1, 4, 4, 4, std::ptr::null(), 0, &mut out_ptr, &mut out_len)
        };
        assert_eq!(rc_empty, NvModStatus::Ok.as_i32());
        assert!(out_ptr.is_null() && out_len == 0);
        unsafe { nv_camera_barcode_wire_free(std::ptr::null_mut(), 0) };

        let payload = "nv://pair?host=10.0.0.2&token=xyz";
        let (w, h, luma) = render_qr_luma(payload, 4, 4);
        let rc_ok = unsafe {
            nv_camera_decode_qr_luma_wire(
                42, w, h, w, luma.as_ptr(), luma.len(), &mut out_ptr, &mut out_len,
            )
        };
        assert_eq!(rc_ok, NvModStatus::Ok.as_i32());
        assert!(!out_ptr.is_null() && out_len > 0);
        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) };
        let mut reader = ByteReader::new(bytes);
        let decoded = Vec::<BarcodeDetected>::decode(&mut reader).expect("decode wire vec");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].session_id, 42);
        assert_eq!(decoded[0].format, BarcodeFormat::Qr);
        assert_eq!(decoded[0].value, payload);
        unsafe { nv_camera_barcode_wire_free(out_ptr, out_len) };
    }
}

#[test]
fn barcode_throttle_suppresses_duplicates_within_window() {
    let mut throttle = BarcodeThrottle::new(250);
    assert!(throttle.should_emit(BarcodeFormat::Qr, "abc", 1000));
    assert!(!throttle.should_emit(BarcodeFormat::Qr, "abc", 1100));
    assert!(!throttle.should_emit(BarcodeFormat::Qr, "abc", 1249));
    assert!(throttle.should_emit(BarcodeFormat::Qr, "xyz", 1100));
    assert!(throttle.should_emit(BarcodeFormat::Code128, "abc", 1100));
    assert!(throttle.should_emit(BarcodeFormat::Qr, "abc", 1250));
    assert!(!throttle.should_emit(BarcodeFormat::Qr, "abc", 1400));

    assert_eq!(normalize_barcode_throttle_ms(0), DEFAULT_BARCODE_THROTTLE_MS);
    assert_eq!(normalize_barcode_throttle_ms(500), 500);
}

#[test]
fn truncate_barcode_value_preserves_utf8_boundary() {
    let multi = "€".repeat(MAX_BARCODE_VALUE_BYTES);
    let truncated = truncate_barcode_value(&multi);
    assert!(truncated.len() <= MAX_BARCODE_VALUE_BYTES);
    assert_eq!(truncated.len() % 3, 0);
}
