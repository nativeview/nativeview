use super::*;

#[test]
fn web_capture_data_url_decoding_downscale_and_backend_contract() {
    let (fmt, bytes) =
        decode_web_capture_data_url("data:image/webp;base64,AQIDBA==").expect("decode");
    assert_eq!((fmt, bytes), (ImageEncodeFormat::Webp, vec![1, 2, 3, 4]));

    let (pw, ph, sc) = fit_web_capture_pixels(4000.0, 2000.0, 4.0).expect("web budget");
    assert!((pw as usize) * (ph as usize) * 4 <= MAX_DECODED_IMAGE_BYTES && sc > 0.0 && sc < 4.0);

    let opts = CaptureOptions {
        format: ImageEncodeFormat::Jpeg,
        quality: 90,
        max_bytes: Some(12),
        min_quality: 20,
        ..CaptureOptions::default()
    };
    let res = encode_web_capture_bounded(100, 100, &opts, |_fmt, q| {
        Ok(format!(
            "data:image/jpeg;base64,{}",
            encode_base64(&vec![0xAAu8; usize::from(q) / 4])
        ))
    })
    .expect("bounded search");
    assert!(res.bytes.len() <= 12 && res.quality < 90 && !res.downscaled);

    let png_opts = CaptureOptions {
        format: ImageEncodeFormat::Png,
        max_bytes: Some(24),
        allow_downscale: true,
        ..CaptureOptions::default()
    };
    let down = encode_web_capture_bounded_with_downscale(
        120,
        80,
        &png_opts,
        |w, h, _, _| {
            Ok(format!(
                "data:image/png;base64,{}",
                encode_base64(&vec![0x55u8; ((w * h) / 200).max(4) as usize])
            ))
        },
        true,
    )
    .expect("downscaled png");
    assert!(down.downscaled && down.bytes.len() <= 24 && down.width < 120);

    let backend = WebCaptureBackend::new(|_, _| {
        Ok(WebCaptureFrame { width: 8, height: 8, rgba: vec![200u8; 8 * 8 * 4] })
    });
    let cap = backend
        .capture(CaptureTarget::Viewport, &CaptureOptions::default())
        .expect("web backend capture");
    assert_eq!((cap.width, cap.height, cap.mime_type), (8, 8, "image/png"));
}
