use super::*;
use crate::cache::{BuildCache, CacheStats};

fn sample_rgba_frame(w: u32, h: u32) -> RgbaFrame {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 255) / w.max(1)) as u8;
            let g = ((y * 255) / h.max(1)) as u8;
            let b = (((x + y) * 127) / (w + h).max(1)) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    RgbaFrame { width: w, height: h, rgba }
}

fn high_frequency_textured_frame(w: u32, h: u32) -> RgbaFrame {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..(w * h) {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let r = (state >> 56) as u8;
        let g = (state >> 48) as u8;
        let b = (state >> 40) as u8;
        rgba.extend_from_slice(&[r, g, b, 255]);
    }
    RgbaFrame { width: w, height: h, rgba }
}

fn inject_exif_orientation_app1(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut app1 = Vec::new();
    app1.extend_from_slice(b"Exif\0\0");
    // Little-endian TIFF header + 1 IFD0 entry (tag 0x0112, type SHORT=3, count=1, value=orientation).
    app1.extend_from_slice(b"II");
    app1.extend_from_slice(&42u16.to_le_bytes());
    app1.extend_from_slice(&8u32.to_le_bytes());
    app1.extend_from_slice(&1u16.to_le_bytes());
    app1.extend_from_slice(&0x0112u16.to_le_bytes());
    app1.extend_from_slice(&3u16.to_le_bytes());
    app1.extend_from_slice(&1u32.to_le_bytes());
    app1.extend_from_slice(&orientation.to_le_bytes());
    app1.extend_from_slice(&0u16.to_le_bytes());
    app1.extend_from_slice(&0u32.to_le_bytes());

    let mut out = Vec::with_capacity(jpeg.len() + app1.len() + 4);
    out.extend_from_slice(&jpeg[..2]); // SOI
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn resizes_png_and_jpeg_preserves_aspect_never_upscales_and_hits_cache() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("out");
    let cache_dir = tmp.path().join("cache");
    fs::create_dir_all(&src_dir).expect("mkdir src");
    fs::create_dir_all(&out_dir).expect("mkdir out");

    let hero_frame = sample_rgba_frame(160, 80); // 2:1 aspect ratio
    let png_bytes = encode_png(&hero_frame).expect("encode png");
    let jpg_bytes = encode_jpeg(&hero_frame, 90).expect("encode jpg");
    let png_path = src_dir.join("hero.png");
    let jpg_path = src_dir.join("banner.jpg");
    fs::write(&png_path, &png_bytes).expect("write png");
    fs::write(&jpg_path, &jpg_bytes).expect("write jpg");

    let inputs = vec![
        ImageSourceInput { logical_path: "images/hero.png".into(), source_path: png_path },
        ImageSourceInput { logical_path: "images/banner.jpg".into(), source_path: jpg_path },
    ];
    let cfg = ImagePipelineConfig {
        widths: vec![40, 80, 320],
        emit_webp: true,
        emit_avif: true,
        quality: 80,
        cwebp_bin: Some(String::new()),
        avifenc_bin: Some(String::new()),
        ..ImagePipelineConfig::default()
    };
    let fake_webp = |frame: &RgbaFrame, _q: u8| -> Result<Vec<u8>, String> {
        let mut buf = b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec();
        buf.extend_from_slice(&frame.width.to_be_bytes());
        buf.extend_from_slice(&frame.height.to_be_bytes());
        Ok(buf)
    };
    let fake_avif = |frame: &RgbaFrame, _q: u8| -> Result<Vec<u8>, String> {
        let mut buf = b"\x00\x00\x00\x10ftypavif".to_vec();
        buf.extend_from_slice(&frame.width.to_be_bytes());
        buf.extend_from_slice(&frame.height.to_be_bytes());
        Ok(buf)
    };
    let encoders = ImageVariantEncoders {
        webp: Some(&fake_webp),
        avif: Some(&fake_avif),
        custom_fingerprint: "fake-v1",
    };
    let cache = BuildCache::new(cache_dir);
    let mut stats1 = CacheStats::default();
    let mut warnings = Vec::new();
    let first = pack_image_assets(
        &inputs,
        &cfg,
        Some(&encoders),
        &mut AssetWriter::new(&out_dir, "assets", false, false, Some(&cache), &mut stats1),
        &mut warnings,
    )
    .expect("pack images first run");

    assert!(stats1.image_misses > 0);
    assert_eq!(stats1.image_hits, 0);

    let hero = first.get("images/hero.png").expect("hero record");
    assert_eq!(hero.intrinsic_width, 160);
    assert_eq!(hero.intrinsic_height, 80);
    assert_eq!(hero.variants.iter().map(|v| v.width).collect::<std::collections::BTreeSet<_>>(), [40, 80, 160].into());
    for v in &hero.variants {
        assert_eq!(v.height * 2, v.width, "must preserve 2:1 aspect ratio: {v:?}");
        let file_bytes = fs::read(out_dir.join(&v.path)).expect("variant file");
        assert_eq!(v.raw_bytes, file_bytes.len() as u64);
        if v.mime == "image/png" {
            let dec = decode_png(&file_bytes, ImageDecodeLimits::default()).expect("decode out png");
            assert_eq!((dec.width, dec.height), (v.width, v.height));
        } else if v.mime == "image/webp" {
            assert_eq!(&file_bytes[..4], b"RIFF");
            assert_eq!(&file_bytes[8..12], b"WEBP");
        } else if v.mime == "image/avif" {
            assert_eq!(&file_bytes[4..12], b"ftypavif");
        }
    }

    let banner = first.get("images/banner.jpg").expect("banner record");
    assert_eq!(banner.intrinsic_width, 160);
    assert_eq!(banner.intrinsic_height, 80);
    assert_eq!(banner.variants.iter().map(|v| v.width).collect::<std::collections::BTreeSet<_>>(), [40, 80, 160].into());
    let jpg_40 = banner
        .variants
        .iter()
        .find(|v| v.width == 40 && v.mime == "image/jpeg")
        .expect("40w jpeg");
    let jpg_40_bytes = fs::read(out_dir.join(&jpg_40.path)).expect("read 40w jpeg");
    let dec_jpg = decode_jpeg(&jpg_40_bytes, ImageDecodeLimits::default()).expect("decode resized jpeg");
    assert_eq!((dec_jpg.width, dec_jpg.height), (40, 20));

    let mut stats2 = CacheStats::default();
    let second = pack_image_assets(
        &inputs,
        &cfg,
        Some(&encoders),
        &mut AssetWriter::new(&out_dir, "assets", false, false, Some(&cache), &mut stats2),
        &mut warnings,
    )
    .expect("pack images second run");
    assert_eq!(stats2.image_misses, 0);
    assert_eq!(stats2.image_hits, stats1.image_misses);
    assert_eq!(first, second);
}

#[test]
fn jpeg_16bit_huffman_codes_exif_orientation_and_corrupt_markers_are_handled() {
    // High-frequency textured image exercises 16-bit Annex K AC Huffman codes (regression for P0 #1).
    let textured = high_frequency_textured_frame(64, 48);
    let jpg = encode_jpeg(&textured, 95).expect("encode textured jpeg without shift panic");
    let dec = decode_jpeg(&jpg, ImageDecodeLimits::default()).expect("round-trip decode textured jpeg");
    assert_eq!((dec.width, dec.height), (64, 48));

    // EXIF Orientation 6 (90 deg CW) swaps dimensions 64x48 -> 48x64 (regression for P1 #6).
    let rotated_jpg = inject_exif_orientation_app1(&jpg, 6);
    let upright = decode_jpeg(&rotated_jpg, ImageDecodeLimits::default()).expect("decode rotated jpeg");
    assert_eq!((upright.width, upright.height), (48, 64));

    // Corrupt unexpected marker inside entropy scan MUST fail with Err (regression for P1 #6).
    let mut corrupt = jpg.clone();
    let len = corrupt.len();
    corrupt[len - 10] = 0xFF;
    corrupt[len - 9] = 0xE2;
    assert!(decode_jpeg(&corrupt, ImageDecodeLimits::default()).is_err());
}

#[test]
fn jpeg_grayscale_single_component_uses_1x1_mcu_and_png_decodes_rgb_trns_and_adam7() {
    // 1. Minimal baseline grayscale JPEG whose SOF0 declares h_samp=2, v_samp=2 (single-component
    //    scan MUST use 1x1 8x8 MCUs per ITU-T T.81 §A.2.2).
    let mut gray_jpg = Vec::new();
    gray_jpg.extend_from_slice(&[0xFF, 0xD8]); // SOI
    // DQT table 0: all 1s
    gray_jpg.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    gray_jpg.extend_from_slice(&[1u8; 64]);
    // SOF0: 8x8, 1 component (id=1, sampling=0x22 -> h=2, v=2, q=0)
    gray_jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 8, 0, 8, 0, 8, 1, 1, 0x22, 0]);
    // DHT DC table 0: 1 code of len 1 -> sym 0 (code 0)
    gray_jpg.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x00]);
    let mut dc_counts = [0u8; 16];
    dc_counts[0] = 1;
    gray_jpg.extend_from_slice(&dc_counts);
    gray_jpg.push(0x00);
    // DHT AC table 0: 1 code of len 1 -> sym 0x00 (EOB, code 0)
    gray_jpg.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x10]);
    let mut ac_counts = [0u8; 16];
    ac_counts[0] = 1;
    gray_jpg.extend_from_slice(&ac_counts);
    gray_jpg.push(0x00);
    // SOS: 1 component id=1, dc=0, ac=0, ss=0, se=63, ah/al=0
    gray_jpg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 1, 1, 0x00, 0, 63, 0]);
    // Entropy data: 1 bit DC=0 + 1 bit AC=EOB (0b00_111111 = 0x3F)
    gray_jpg.push(0x3F);
    gray_jpg.extend_from_slice(&[0xFF, 0xD9]); // EOI

    let dec_gray = decode_jpeg(&gray_jpg, ImageDecodeLimits::default())
        .expect("decode single-component grayscale JPEG with SOF0 h=2,v=2");
    assert_eq!((dec_gray.width, dec_gray.height), (8, 8));
    // All pixels should be mid-gray (~128) with alpha 255.
    assert_eq!(dec_gray.rgba[0], 128);
    assert_eq!(dec_gray.rgba[3], 255);

    // 2. RGB PNG (color_type=2) with tRNS key color (10, 20, 30) -> alpha 0 on matching pixel, 255 on others.
    let raw_rgb = vec![
        0u8, 10, 20, 30, 40, 50, 60, // row 0: pixel (0,0) transparent key, (1,0) opaque
    ];
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut enc, &raw_rgb).expect("zlib");
    let z = enc.finish().expect("finish zlib");
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let push_chunk = |out: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(ctype);
        out.extend_from_slice(data);
        let mut crc = 0xFFFF_FFFFu32;
        for &b in ctype.iter().chain(data.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let m = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & m);
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&2u32.to_be_bytes());
    ihdr[4..8].copy_from_slice(&1u32.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 2; // RGB
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"tRNS", &[0, 10, 0, 20, 0, 30]);
    push_chunk(&mut png, b"IDAT", &z);
    push_chunk(&mut png, b"IEND", &[]);
    let dec_trns = decode_png(&png, ImageDecodeLimits::default()).expect("decode RGB tRNS PNG");
    assert_eq!(&dec_trns.rgba[0..4], &[10, 20, 30, 0]);
    assert_eq!(&dec_trns.rgba[4..8], &[40, 50, 60, 255]);

    // 3. Adam7 interlaced 2x2 RGBA PNG (interlace=1):
    //    pass 1 (x=0,y=0): pixel (0,0) = [1,2,3,255]
    //    pass 5 (x=1,y=0): pixel (1,0) = [4,5,6,255]
    //    pass 7 (y=1, x=0..2): pixels (0,1) = [7,8,9,255], (1,1) = [10,11,12,255]
    let raw_a7 = vec![
        0, 1, 2, 3, 255, // pass 1 (1x1)
        0, 4, 5, 6, 255, // pass 6 (x_start=1, x_step=2, y_start=0, y_step=2 -> 1x1)
        0, 7, 8, 9, 255, 10, 11, 12, 255, // pass 7 (x_start=0, x_step=1, y_start=1, y_step=2 -> 2x1)
    ];
    let mut enc2 = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut enc2, &raw_a7).expect("zlib");
    let z2 = enc2.finish().expect("finish zlib");
    let mut png_a7 = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr2 = [0u8; 13];
    ihdr2[0..4].copy_from_slice(&2u32.to_be_bytes());
    ihdr2[4..8].copy_from_slice(&2u32.to_be_bytes());
    ihdr2[8] = 8;
    ihdr2[9] = 6;
    ihdr2[12] = 1; // Adam7
    push_chunk(&mut png_a7, b"IHDR", &ihdr2);
    push_chunk(&mut png_a7, b"IDAT", &z2);
    push_chunk(&mut png_a7, b"IEND", &[]);
    let dec_a7 = decode_png(&png_a7, ImageDecodeLimits::default()).expect("decode Adam7 PNG");
    assert_eq!(
        dec_a7.rgba,
        vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
    );
}

#[test]
fn resize_rejects_truncated_rgba_and_pipeline_rejects_bombs_and_traversal() {
    let bad = RgbaFrame {
        width: 10,
        height: 10,
        rgba: vec![0u8; 16],
    };
    assert!(resize_box_average(&bad, 5, 5).is_err());

    let tmp = tempfile::tempdir().expect("tempdir");
    let small = encode_png(&sample_rgba_frame(16, 16)).expect("png");
    let p = tmp.path().join("tiny.png");
    fs::write(&p, &small).expect("write");

    let cfg = ImagePipelineConfig {
        max_dimension: 8,
        ..ImagePipelineConfig::default()
    };
    let mut stats = CacheStats::default();
    let mut warnings = Vec::new();
    let err = pack_image_assets(
        &[ImageSourceInput { logical_path: "img.png".into(), source_path: p.clone() }],
        &cfg,
        None,
        &mut AssetWriter::new(tmp.path(), "assets", false, false, None, &mut stats),
        &mut warnings,
    )
    .unwrap_err();
    assert!(err.to_string().contains("exceed max dimension"), "{err}");

    let err2 = pack_image_assets(
        &[ImageSourceInput { logical_path: "../escape.png".into(), source_path: p }],
        &ImagePipelineConfig::default(),
        None,
        &mut AssetWriter::new(tmp.path(), "assets", false, false, None, &mut stats),
        &mut warnings,
    )
    .unwrap_err();
    assert!(err2.to_string().contains("logical_path"), "{err2}");
}
