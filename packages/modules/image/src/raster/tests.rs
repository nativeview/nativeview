//! Unit tests for EXIF orientation (`1..=8`), rectangular + circular crop, premultiplied resize,
//! pure-Rust PNG/JPEG/WebP encoding, and `max_bytes` size-bound enforcement.

use crate::cache::DecodedImage;
use crate::raster::{
    apply_exif_orientation, crop_image, encode_image_bounded, encode_rgba_jpeg, encode_rgba_webp,
    fit_within, parse_exif_orientation, process_decoded_image, resize_image, CropRect,
    ExifOrientation, ImageEncodeFormat, ImageEncodeOptions, ImagePipelineOptions, ImageRasterError,
    NormalizedCrop, ResizeFilter,
};

fn build_synthetic_jpeg_with_exif(orientation: u16, little_endian: bool) -> Vec<u8> {
    let mut tiff = Vec::new();
    if little_endian {
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&0u16.to_le_bytes());
    } else {
        tiff.extend_from_slice(b"MM");
        tiff.extend_from_slice(&42u16.to_be_bytes());
        tiff.extend_from_slice(&8u32.to_be_bytes());
        tiff.extend_from_slice(&1u16.to_be_bytes());
        tiff.extend_from_slice(&0x0112u16.to_be_bytes());
        tiff.extend_from_slice(&3u16.to_be_bytes());
        tiff.extend_from_slice(&1u32.to_be_bytes());
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&0u16.to_be_bytes());
    }
    let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    let seg_len = (2 + 6 + tiff.len()) as u16;
    jpg.extend_from_slice(&seg_len.to_be_bytes());
    jpg.extend_from_slice(b"Exif\0\0");
    jpg.extend_from_slice(&tiff);
    jpg.extend_from_slice(&[0xFF, 0xD9]);
    jpg
}

#[test]
fn exif_parser_and_all_eight_orientations_preserve_exact_pixels() {
    for code in 1u16..=8 {
        let want = ExifOrientation::try_from_u16(code).expect("valid orientation");
        assert_eq!(parse_exif_orientation(&build_synthetic_jpeg_with_exif(code, true)), Some(want));
        assert_eq!(parse_exif_orientation(&build_synthetic_jpeg_with_exif(code, false)), Some(want));
    }
    assert_eq!(ExifOrientation::try_from_u16(0), None);
    assert_eq!(ExifOrientation::try_from_u16(9), None);

    // 3x2 distinct pixels: (x, y) encoded in (R=x*50, G=y*100, B=x+y*3, A=255).
    let mut rgba = Vec::new();
    for y in 0..2u8 {
        for x in 0..3u8 {
            rgba.extend_from_slice(&[x * 50, y * 100, x + y * 3, 255]);
        }
    }
    let img = DecodedImage::from_rgba(3, 2, rgba).expect("3x2");
    let px = |im: &DecodedImage, x: u32, y: u32| -> [u8; 4] {
        let off = ((y * im.width() + x) * 4) as usize;
        [im.rgba()[off], im.rgba()[off + 1], im.rgba()[off + 2], im.rgba()[off + 3]]
    };

    let rot90 = apply_exif_orientation(&img, ExifOrientation::Rotate90).expect("rot90");
    assert_eq!((rot90.width(), rot90.height()), (2, 3));
    // (0,0) -> (1,0), (2,0) -> (1,2), (0,1) -> (0,0)
    assert_eq!(px(&rot90, 1, 0), px(&img, 0, 0));
    assert_eq!(px(&rot90, 1, 2), px(&img, 2, 0));
    assert_eq!(px(&rot90, 0, 0), px(&img, 0, 1));

    // Rotating 90° four times returns exact identity.
    let mut cur = img.clone();
    for _ in 0..4 {
        cur = apply_exif_orientation(&cur, ExifOrientation::Rotate90).expect("rot90");
    }
    assert_eq!((cur.width(), cur.height()), (3, 2));
    assert_eq!(cur.rgba(), img.rgba());

    // FlipH + FlipV == Rotate180.
    let fh = apply_exif_orientation(&img, ExifOrientation::FlipHorizontal).expect("fh");
    let fhv = apply_exif_orientation(&fh, ExifOrientation::FlipVertical).expect("fv");
    let r180 = apply_exif_orientation(&img, ExifOrientation::Rotate180).expect("r180");
    assert_eq!(fhv.rgba(), r180.rgba());

    // Transpose + Transverse + Rotate270 swap dimensions cleanly.
    for ori in [
        ExifOrientation::Transpose,
        ExifOrientation::Transverse,
        ExifOrientation::Rotate270,
    ] {
        let out = apply_exif_orientation(&img, ori).expect("swap ori");
        assert_eq!((out.width(), out.height()), (2, 3));
    }
}

#[test]
fn crop_circular_mask_resize_and_empty_crop_errors() {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16u8 {
        for x in 0..16u8 {
            rgba.extend_from_slice(&[x * 16, y * 16, 180, 255]);
        }
    }
    let img = DecodedImage::from_rgba(16, 16, rgba).expect("16x16");

    // 0x0 and out-of-bounds crops return Err(EmptyCrop).
    assert_eq!(crop_image(&img, CropRect::new(0, 0, 0, 8), false).unwrap_err(), ImageRasterError::EmptyCrop);
    assert_eq!(crop_image(&img, CropRect::new(20, 0, 4, 4), false).unwrap_err(), ImageRasterError::EmptyCrop);
    assert_eq!(
        NormalizedCrop { x: 0.0, y: 0.0, width: 0.0, height: 0.5 }.to_pixel_rect(16, 16).unwrap_err(),
        ImageRasterError::EmptyCrop
    );

    // Circular mask keeps center opaque and zeroes corner alpha.
    let circ = crop_image(&img, CropRect::new(2, 2, 12, 12), true).expect("circular crop");
    assert_eq!((circ.width(), circ.height()), (12, 12));
    assert_eq!(circ.rgba()[3], 0, "top-left corner masked out");
    let center_a = circ.rgba()[((6 * 12 + 6) * 4) + 3];
    assert_eq!(center_a, 255, "center remains opaque");

    // Premultiplied BoxAverage resize preserves pure red next to transparent without black halo.
    let mut edge = vec![0u8; 4 * 2 * 4];
    for i in 0..4 {
        edge[i * 4..i * 4 + 4].copy_from_slice(&[255, 0, 0, 255]);
    }
    let edge_img = DecodedImage::from_rgba(4, 2, edge).expect("4x2");
    let down = resize_image(&edge_img, 2, 1, ResizeFilter::BoxAverage).expect("box resize");
    assert_eq!(down.rgba()[0], 255, "no dark fringe bleed");
    assert!(down.rgba()[3] >= 120 && down.rgba()[3] <= 135);

    let fitted = fit_within(&img, 8, 4, ResizeFilter::Bilinear).expect("fit");
    assert_eq!((fitted.width(), fitted.height()), (4, 4));
}

#[test]
fn pure_rust_jpeg_webp_png_and_size_bound_enforcement() {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64u32 {
        for x in 0..64u32 {
            rgba.extend_from_slice(&[((x * 4) % 256) as u8, ((y * 4) % 256) as u8, ((x ^ y) * 3) as u8, 255]);
        }
    }
    let img = DecodedImage::from_rgba(64, 64, rgba.clone()).expect("64x64");

    let jpg = encode_rgba_jpeg(64, 64, &rgba, 80, [255, 255, 255]).expect("jpeg");
    assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
    assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);

    let webp = encode_rgba_webp(64, 64, &rgba).expect("webp");
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    assert_eq!(&webp[12..16], b"VP8L");

    // Bounded encode enforces `max_bytes` cleanly and rejects impossible 10-byte limit.
    let bounded = encode_image_bounded(
        &img,
        ImageEncodeOptions {
            format: ImageEncodeFormat::Jpeg,
            quality: 95,
            max_bytes: Some(2500),
            min_quality: 20,
            allow_downscale: true,
            background_rgb: [255, 255, 255],
        },
    )
    .expect("bounded jpeg");
    assert!(bounded.bytes.len() <= 2500);

    let impossible = encode_image_bounded(
        &img,
        ImageEncodeOptions {
            format: ImageEncodeFormat::Png,
            max_bytes: Some(10),
            ..ImageEncodeOptions::default()
        },
    );
    assert!(matches!(impossible, Err(ImageRasterError::SizeBoundExceeded { .. })));

    let piped = process_decoded_image(
        &img,
        ImagePipelineOptions {
            orientation: Some(ExifOrientation::Rotate90),
            crop: Some(CropRect::new(8, 8, 32, 32)),
            circular_mask: true,
            max_dimensions: Some((16, 16)),
            encode: ImageEncodeOptions {
                format: ImageEncodeFormat::Png,
                ..ImageEncodeOptions::default()
            },
            ..ImagePipelineOptions::default()
        },
    )
    .expect("pipeline");
    assert_eq!((piped.width, piped.height), (16, 16));
    assert_eq!(&piped.bytes[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn box_average_uses_exact_fractional_weights_and_checked_exif_offsets() {
    // 3 -> 2 horizontal downsample: source pixels [0, 0, 255] ->
    // dst 0 spans [0, 1.5] = (1.0 * 0 + 0.5 * 0) / 1.5 = 0;
    // dst 1 spans [1.5, 3.0] = (0.5 * 0 + 1.0 * 255) / 1.5 = 170.
    let rgba = vec![
        0, 0, 0, 255,
        0, 0, 0, 255,
        255, 0, 0, 255,
    ];
    let img = DecodedImage::from_rgba(3, 1, rgba).expect("3x1");
    let down = resize_image(&img, 2, 1, ResizeFilter::BoxAverage).expect("3->2");
    assert_eq!(down.rgba()[0], 0);
    assert!((i16::from(down.rgba()[4]) - 170).abs() <= 1, "expected ~170, got {}", down.rgba()[4]);

    // Malformed EXIF TIFF header with overflowing IFD0 offset must return None without panicking.
    let mut bad_tiff = Vec::new();
    bad_tiff.extend_from_slice(b"II");
    bad_tiff.extend_from_slice(&42u16.to_le_bytes());
    bad_tiff.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(crate::raster::parse_tiff_orientation(&bad_tiff), None);

    // Unified NormalizedCrop::to_pixel_rect guarantees minimum 1px for positive non-empty crops.
    let tiny = NormalizedCrop { x: 0.999, y: 0.999, width: 0.001, height: 0.001 }
        .to_pixel_rect(100, 100)
        .expect("tiny positive crop");
    assert_eq!(tiny, CropRect::new(99, 99, 1, 1));
}

#[test]
fn box_average_strong_opaque_upscale_keeps_every_pixel_opaque() {
    let img = DecodedImage::from_rgba(1, 1, vec![10, 200, 30, 255]).expect("1x1");
    let up = resize_image(&img, 1001, 1001, ResizeFilter::BoxAverage).expect("1 -> 1001 upscale");
    assert_eq!((up.width(), up.height()), (1001, 1001));
    assert!(up.rgba().as_chunks::<4>().0.iter().all(|&p| p == [10, 200, 30, 255]), "upscale must not zero pixels");

    // Half-transparent source keeps straight color and exact alpha on strong upscale too.
    let half = DecodedImage::from_rgba(1, 1, vec![40, 80, 120, 128]).expect("1x1 half");
    let up_half = resize_image(&half, 1500, 3, ResizeFilter::BoxAverage).expect("1 -> 1500x3");
    assert!(up_half.rgba().as_chunks::<4>().0.iter().all(|&p| p == [40, 80, 120, 128]));
}

#[test]
fn normalized_crop_rejects_disjoint_regions_and_clips_partial_overlap() {
    for disjoint in [
        NormalizedCrop { x: 1.0, y: 0.0, width: 0.3, height: 0.5 },
        NormalizedCrop { x: 1.2, y: 0.0, width: 0.3, height: 0.5 },
        NormalizedCrop { x: 0.0, y: 1.0, width: 0.3, height: 0.5 },
        NormalizedCrop { x: -0.5, y: 0.0, width: 0.5, height: 0.5 },
        NormalizedCrop { x: 0.0, y: -0.75, width: 0.5, height: 0.25 },
    ] {
        assert_eq!(disjoint.to_pixel_rect(100, 100).unwrap_err(), ImageRasterError::EmptyCrop, "{disjoint:?}");
    }
    let partial = NormalizedCrop { x: -0.25, y: 0.75, width: 0.5, height: 0.5 }
        .to_pixel_rect(100, 100)
        .expect("partial overlap clips");
    assert_eq!(partial, CropRect::new(0, 75, 25, 25));
}

#[test]
fn exif_rejects_multi_count_orientation_and_missing_marker_prefix() {
    // Orientation entry with `count = 2` is malformed (TIFF spec: SHORT, count 1).
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&2u32.to_le_bytes());
    tiff.extend_from_slice(&6u16.to_le_bytes());
    tiff.extend_from_slice(&0u16.to_le_bytes());
    assert_eq!(crate::raster::parse_tiff_orientation(&tiff), None);

    // APP1 segment whose `0xFF` marker prefix is missing must not be parsed as a marker.
    let valid = build_synthetic_jpeg_with_exif(6, true);
    assert_eq!(parse_exif_orientation(&valid), Some(ExifOrientation::Rotate90));
    let mut no_prefix = valid.clone();
    no_prefix.remove(2);
    assert_eq!(parse_exif_orientation(&no_prefix), None);
}
