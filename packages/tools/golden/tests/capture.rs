//! Native host bitmap adapters (strided RGBA8, BGRA8, premultiplied BGRA8/RGBA8) and Web CDP
//! base64-PNG adapters.

use std::path::PathBuf;

use nativeview_golden::{
    GoldenArtifactDir, GoldenDiffConfig, GoldenDiffError, GoldenFileMode, GoldenFileOutcome,
    RgbaImage, assert_cdp_golden_file, check_golden_file, compare_png_bytes, encode_png,
    from_bgra8_strided, from_cdp_base64_png, from_premultiplied_bgra8_strided,
    from_premultiplied_rgba8_strided, from_rgba8_strided,
};

fn encode_b64_test(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn scratch(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("nv-golden-capture-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn strided_rgba8_and_bgra8_adapters_strip_padding_and_validate_bounds() {
    let mut expected = RgbaImage::new(3, 2, [0; 4]);
    expected.set_pixel(0, 0, [10, 20, 30, 255]);
    expected.set_pixel(1, 0, [40, 50, 60, 128]);
    expected.set_pixel(2, 0, [70, 80, 90, 0]);
    expected.set_pixel(0, 1, [200, 150, 100, 255]);
    expected.set_pixel(1, 1, [12, 34, 56, 78]);
    expected.set_pixel(2, 1, [255, 254, 253, 252]);

    // 3 * 4 = 12 bytes/row, padded to stride = 19 bytes (7 garbage padding bytes per row).
    let mut rgba_strided = Vec::new();
    let mut bgra_strided = Vec::new();
    for y in 0..2 {
        let row = expected.view().row(y);
        rgba_strided.extend_from_slice(row);
        for &[r, g, b, a] in row.as_chunks::<4>().0 {
            bgra_strided.extend_from_slice(&[b, g, r, a]);
        }
        if y == 0 {
            rgba_strided.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x11, 0x22, 0x33]);
            bgra_strided.extend_from_slice(&[0xFA, 0xCE, 0xCA, 0xFE, 0x44, 0x55, 0x66]);
        }
    }
    // Last row needs only `width * 4` bytes (no trailing padding required on final row).
    assert_eq!(rgba_strided.len(), 19 + 12);

    assert_eq!(from_rgba8_strided(3, 2, 19, &rgba_strided).unwrap(), expected);
    assert_eq!(from_bgra8_strided(3, 2, 19, &bgra_strided).unwrap(), expected);

    // Empty 0x0 succeeds cleanly.
    assert_eq!(from_rgba8_strided(0, 0, 0, &[]).unwrap(), RgbaImage::new(0, 0, [0; 4]));
    assert_eq!(from_bgra8_strided(0, 0, 0, &[]).unwrap(), RgbaImage::new(0, 0, [0; 4]));

    // Hostile bounds / stride / overflow cases rejected cleanly.
    assert!(matches!(
        from_rgba8_strided(3, 2, 11, &rgba_strided),
        Err(GoldenDiffError::InvalidView { .. })
    ));
    assert!(matches!(
        from_bgra8_strided(3, 2, 19, &bgra_strided[..30]),
        Err(GoldenDiffError::InvalidView { .. })
    ));
    assert!(matches!(
        from_bgra8_strided(u32::MAX, 2, usize::MAX, &[]),
        Err(GoldenDiffError::InvalidView { .. })
    ));
    assert!(matches!(
        from_premultiplied_bgra8_strided(u32::MAX, u32::MAX, 4, &[]),
        Err(GoldenDiffError::InvalidView { .. })
    ));
}

#[test]
fn premultiplied_bgra8_and_rgba8_handle_zero_opaque_clamping_and_mid_alpha_roundtrip() {
    // 5x1 strip exercising:
    // x=0: a == 0 with non-zero premul channels -> must become [0, 0, 0, 0]
    // x=1: a == 255 -> lossless identity
    // x=2: out-of-gamut rgb > a (r=250, g=100, b=50, a=80) -> r & g clamp to 255, b unpremultiplies
    // x=3: mid-alpha a=128 exact roundtrip of straight [200, 100, 50, 128]
    // x=4: low-alpha a=17 roundtrip of straight [255, 128, 0, 17]
    let premul = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
    let p3 = [premul(200, 128), premul(100, 128), premul(50, 128), 128];
    let p4 = [premul(255, 17), premul(128, 17), premul(0, 17), 17];

    let rgba_premul_pixels: [[u8; 4]; 5] = [
        [99, 88, 77, 0],
        [12, 34, 56, 255],
        [250, 100, 50, 80],
        p3,
        p4,
    ];
    let mut bgra_buf = Vec::new();
    let mut rgba_buf = Vec::new();
    for &[r, g, b, a] in &rgba_premul_pixels {
        bgra_buf.extend_from_slice(&[b, g, r, a]);
        rgba_buf.extend_from_slice(&[r, g, b, a]);
    }
    bgra_buf.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
    rgba_buf.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]);

    let from_bgra = from_premultiplied_bgra8_strided(5, 1, 24, &bgra_buf).unwrap();
    let from_rgba = from_premultiplied_rgba8_strided(5, 1, 24, &rgba_buf).unwrap();
    assert_eq!(from_bgra, from_rgba);

    assert_eq!(from_bgra.pixel(0, 0), Some([0, 0, 0, 0]));
    assert_eq!(from_bgra.pixel(1, 0), Some([12, 34, 56, 255]));
    assert_eq!(
        from_bgra.pixel(2, 0),
        Some([255, 255, ((50u32 * 255 + 40) / 80) as u8, 80])
    );

    let px3 = from_bgra.pixel(3, 0).unwrap();
    assert_eq!(px3[3], 128);
    assert!(px3[0].abs_diff(200) <= 1, "r={}", px3[0]);
    assert!(px3[1].abs_diff(100) <= 1, "g={}", px3[1]);
    assert!(px3[2].abs_diff(50) <= 1, "b={}", px3[2]);

    let px4 = from_bgra.pixel(4, 0).unwrap();
    assert_eq!(px4[3], 17);
    assert_eq!(px4[0], 255);
    assert!(px4[1].abs_diff(128) <= 8, "low-alpha quantization g={}", px4[1]);
    assert_eq!(px4[2], 0);
}

#[test]
fn cdp_base64_png_roundtrip_padding_modes_compare_png_bytes_and_hostile_inputs() {
    // Exercise PNG sizes hitting all 3 base64 padding remainders (0, 1, 2 '=' chars).
    let mut saw_pad = [false; 3];
    for w in 1u32..=12 {
        let mut img = RgbaImage::new(w, 3, [15, 23, 42, 255]);
        img.set_pixel(0, 0, [w as u8 * 17, 120, 210, 180]);
        let png = encode_png(img.view()).expect("encode png");
        let b64 = encode_b64_test(&png);
        let pad_count = b64.bytes().rev().take_while(|&b| b == b'=').count();
        saw_pad[pad_count] = true;

        let decoded = from_cdp_base64_png(&b64).expect("decode cdp base64 png");
        assert_eq!(decoded, img);

        let same = compare_png_bytes(&png, &png, &GoldenDiffConfig::strict()).unwrap();
        assert!(same.passed && same.mismatched_pixels == 0);
    }
    assert!(
        saw_pad.iter().all(|&seen| seen),
        "expected tests to cover 0, 1, and 2 base64 padding bytes: {saw_pad:?}"
    );

    // compare_png_bytes reports mismatches and dimension errors accurately.
    let img_a = RgbaImage::new(4, 4, [10, 20, 30, 255]);
    let mut img_b = img_a.clone();
    img_b.set_pixel(2, 1, [240, 10, 10, 255]);
    let png_a = encode_png(img_a.view()).unwrap();
    let png_b = encode_png(img_b.view()).unwrap();
    let rep = compare_png_bytes(&png_a, &png_b, &GoldenDiffConfig::strict()).unwrap();
    assert!(!rep.passed && rep.mismatched_pixels == 1);

    let png_small = encode_png(RgbaImage::new(2, 2, [0; 4]).view()).unwrap();
    assert_eq!(
        compare_png_bytes(&png_a, &png_small, &GoldenDiffConfig::strict()).unwrap_err(),
        GoldenDiffError::DimensionMismatch {
            expected: (4, 4),
            actual: (2, 2),
        }
    );

    // Hostile base64 inputs must return Base64Decode.
    for bad_b64 in [
        "",
        "ABC",       // not multiple of 4
        "AB=C",      // '=' in position 2 without trailing '='
        "AA==AAAA",  // '=' padding before final quantum
        "AB==",      // non-zero trailing pad bits (v1 = 1 -> 1 & 0x0f != 0)
        "AAB=",      // non-zero trailing pad bits (v2 = 1 -> 1 & 0x03 != 0)
        "AA!A",      // invalid character
        "AAAA\n",    // whitespace not allowed in strict mode
    ] {
        assert!(
            matches!(from_cdp_base64_png(bad_b64), Err(GoldenDiffError::Base64Decode(_))),
            "expected Base64Decode for {bad_b64:?}"
        );
    }

    // Valid base64 of non-PNG bytes must return PngDecode.
    let not_png_b64 = encode_b64_test(b"not a png payload");
    assert!(matches!(
        from_cdp_base64_png(&not_png_b64),
        Err(GoldenDiffError::PngDecode(_))
    ));

    // assert_cdp_golden_file matches an existing reference cleanly.
    let root = scratch("cdp-ref");
    let reference = root.join("goldens/page.png");
    let artifacts = GoldenArtifactDir::new(root.join("artifacts")).unwrap();
    assert_eq!(
        check_golden_file(
            &reference,
            img_a.view(),
            &GoldenDiffConfig::strict(),
            GoldenFileMode::Bless,
            &artifacts,
        ),
        Ok(GoldenFileOutcome::Blessed)
    );
    let b64_a = encode_b64_test(&png_a);
    assert_cdp_golden_file(&reference, &b64_a, &GoldenDiffConfig::strict(), None);
    let _ = std::fs::remove_dir_all(&root);
}
