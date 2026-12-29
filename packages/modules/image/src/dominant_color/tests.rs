use nativeview_abi::num::oklch::{mix_srgb_rgba, oklch_to_srgb_rgba};
use nativeview_abi::{wcag_contrast_ratio, ColorRgba};

use super::*;

fn solid_rgba(width: u32, height: u32, color: ColorRgba) -> Vec<u8> {
    let count = (width as usize) * (height as usize);
    let mut buf = Vec::with_capacity(count * 4);
    for _ in 0..count {
        buf.extend_from_slice(&[color.r, color.g, color.b, color.a]);
    }
    buf
}

fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

fn rgba_to_premul(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let a = u32::from(px[3]);
        out.push(((u32::from(px[0]) * a + 127) / 255) as u8);
        out.push(((u32::from(px[1]) * a + 127) / 255) as u8);
        out.push(((u32::from(px[2]) * a + 127) / 255) as u8);
        out.push(px[3]);
    }
    out
}

fn assert_wash_wcag_aa(palette: CoverWashPalette, label: &str) {
    for (name, wash) in [("light", palette.light), ("dark", palette.dark)] {
        let fg = wash.suggested_foreground;
        let c_start = wcag_contrast_ratio(wash.wash_start, fg);
        let c_end = wcag_contrast_ratio(wash.wash_end, fg);
        let mid = mix_srgb_rgba(wash.wash_start, wash.wash_end, 0.5);
        let c_mid = wcag_contrast_ratio(mid, fg);
        let scrim_start = wash.scrim.flatten_onto(wash.wash_start);
        let scrim_end = wash.scrim.flatten_onto(wash.wash_end);
        let c_scrim_start = wcag_contrast_ratio(scrim_start, fg);
        let c_scrim_end = wcag_contrast_ratio(scrim_end, fg);
        assert!(c_start >= WCAG_AA_MIN_CONTRAST, "{label} ({name}) wash_start contrast {c_start} < 4.5");
        assert!(c_end >= WCAG_AA_MIN_CONTRAST, "{label} ({name}) wash_end contrast {c_end} < 4.5");
        assert!(c_mid >= WCAG_AA_MIN_CONTRAST, "{label} ({name}) mid contrast {c_mid} < 4.5");
        assert!(
            c_scrim_start >= WCAG_AA_MIN_CONTRAST,
            "{label} ({name}) scrim/start contrast {c_scrim_start} < 4.5"
        );
        assert!(
            c_scrim_end >= WCAG_AA_MIN_CONTRAST,
            "{label} ({name}) scrim/end contrast {c_scrim_end} < 4.5"
        );
    }
}

#[test]
fn empty_zero_dim_truncated_and_overflowing_strides_fall_back_safely() {
    let cases: [(&str, &[u8], u32, u32, usize); 7] = [
        ("empty", &[], 0, 0, 0),
        ("zero_width", &[255; 16], 0, 4, 0),
        ("zero_height", &[255; 16], 4, 0, 16),
        ("stride_too_small", &[255; 64], 4, 4, 12),
        ("truncated_by_one", &[255; 63], 4, 4, 16),
        ("overflow_stride", &[255; 16], 2, 4, usize::MAX),
        ("overflow_dims", &[255; 16], u32::MAX, u32::MAX, 4),
    ];
    for (name, buf, w, h, stride) in cases {
        assert_eq!(
            try_extract_dominant_color(buf, w, h, stride, PixelFormat::Rgba8),
            None,
            "{name} should return None"
        );
        let pal = extract_cover_wash_palette(buf, w, h, stride, PixelFormat::Rgba8);
        assert!(pal.is_fallback, "{name} should mark is_fallback");
        assert_eq!(pal.dominant, DEFAULT_NEUTRAL_DOMINANT, "{name} fallback color");
        assert_wash_wcag_aa(pal, name);
    }
}

#[test]
fn single_pixel_solid_white_black_and_transparent() {
    let p1 = [42, 158, 224, 255];
    assert_eq!(
        try_extract_dominant_color(&p1, 1, 1, 4, PixelFormat::Rgba8),
        Some(ColorRgba::rgb(42, 158, 224))
    );

    let white = solid_rgba(16, 16, ColorRgba::WHITE);
    let pal_w = extract_cover_wash_palette(&white, 16, 16, 64, PixelFormat::Rgba8);
    assert!(!pal_w.is_fallback);
    assert_eq!(pal_w.dominant, ColorRgba::WHITE);
    assert_wash_wcag_aa(pal_w, "solid_white");

    let black = solid_rgba(16, 16, ColorRgba::BLACK);
    let pal_b = extract_cover_wash_palette(&black, 16, 16, 64, PixelFormat::Rgba8);
    assert!(!pal_b.is_fallback);
    assert_eq!(pal_b.dominant, ColorRgba::BLACK);
    assert_wash_wcag_aa(pal_b, "solid_black");

    let transparent = solid_rgba(16, 16, ColorRgba::rgba(255, 0, 0, 0));
    let pal_t = extract_cover_wash_palette(&transparent, 16, 16, 64, PixelFormat::Rgba8);
    assert!(pal_t.is_fallback);
    assert_eq!(pal_t.dominant, DEFAULT_NEUTRAL_DOMINANT);
    assert_wash_wcag_aa(pal_t, "all_transparent");

    let near_transparent = solid_rgba(8, 8, ColorRgba::rgba(255, 0, 0, ALPHA_THRESHOLD - 1));
    assert_eq!(
        try_extract_dominant_color(&near_transparent, 8, 8, 32, PixelFormat::Rgba8),
        None
    );
}

#[test]
fn vibrant_album_cover_with_thick_white_border_picks_artwork_color() {
    // 64x64 cover with 75% white sleeve border and 25% vibrant coral-red center art.
    let (w, h) = (64u32, 64u32);
    let mut buf = solid_rgba(w, h, ColorRgba::rgb(252, 252, 252));
    for y in 16..48usize {
        for x in 16..48usize {
            let off = (y * w as usize + x) * 4;
            buf[off..off + 4].copy_from_slice(&[225, 48, 82, 255]);
        }
    }
    let pal = extract_cover_wash_palette(&buf, w, h, (w * 4) as usize, PixelFormat::Rgba8);
    assert!(!pal.is_fallback);
    assert!(pal.dominant.r >= 210 && pal.dominant.g <= 65 && pal.dominant.b <= 95, "got {:?}", pal.dominant);
    assert_wash_wcag_aa(pal, "album_white_border");
}

#[test]
fn duotone_gradient_is_deterministic_chromatic_and_contrast_safe() {
    let (w, h) = (128u32, 128u32);
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let t = y as f32 / (h - 1) as f32;
        let r = (20.0 + 170.0 * t) as u8;
        let g = (190.0 - 110.0 * t) as u8;
        let b = (235.0 - 10.0 * t) as u8;
        for _ in 0..w {
            buf.extend_from_slice(&[r, g, b, 255]);
        }
    }
    let p1 = extract_cover_wash_palette(&buf, w, h, (w * 4) as usize, PixelFormat::Rgba8);
    let p2 = extract_cover_wash_palette(&buf, w, h, (w * 4) as usize, PixelFormat::Rgba8);
    assert_eq!(p1, p2);
    assert!(!p1.is_fallback);
    assert_wash_wcag_aa(p1, "duotone_gradient");
}

#[test]
fn bgra_and_premultiplied_formats_match_straight_rgba_and_respect_padded_stride() {
    let (w, h) = (32u32, 24u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            if (x + y) % 5 == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                rgba.extend_from_slice(&[36, 178, 140, 200]);
            }
        }
    }
    let bgra = rgba_to_bgra(&rgba);
    let premul_rgba = rgba_to_premul(&rgba);
    let premul_bgra = rgba_to_bgra(&premul_rgba);
    let stride = (w * 4) as usize;

    let pal_rgba = extract_cover_wash_palette(&rgba, w, h, stride, PixelFormat::Rgba8);
    let pal_bgra = extract_cover_wash_palette(&bgra, w, h, stride, PixelFormat::Bgra8);
    assert_eq!(pal_rgba, pal_bgra, "BGRA8 and RGBA8 must produce identical palettes");

    let pal_pr = extract_cover_wash_palette(&premul_rgba, w, h, stride, PixelFormat::PremultipliedRgba8);
    let pal_pb = extract_cover_wash_palette(&premul_bgra, w, h, stride, PixelFormat::PremultipliedBgra8);
    assert_eq!(pal_pr, pal_pb, "Premultiplied BGRA8 and RGBA8 must match identically");
    assert!(pal_rgba.dominant.r.abs_diff(pal_pr.dominant.r) <= 2);
    assert!(pal_rgba.dominant.g.abs_diff(pal_pr.dominant.g) <= 2);
    assert!(pal_rgba.dominant.b.abs_diff(pal_pr.dominant.b) <= 2);

    // Padded stride with junk padding bytes must yield the exact same result as tight stride.
    let pad_stride = stride + 20;
    let mut padded = vec![0xFFu8; pad_stride * h as usize];
    for row in 0..h as usize {
        padded[row * pad_stride..row * pad_stride + stride]
            .copy_from_slice(&rgba[row * stride..(row + 1) * stride]);
    }
    let pal_padded = extract_cover_wash_palette(&padded, w, h, pad_stride, PixelFormat::Rgba8);
    assert_eq!(pal_rgba, pal_padded, "padded stride bytes must never leak into sampling");

    // Out-of-range premultiplied channels (r > a) clamp cleanly without overflow.
    let bad_premul = [255u8, 250, 240, 64];
    let c = try_extract_dominant_color(&bad_premul, 1, 1, 4, PixelFormat::PremultipliedRgba8);
    assert_eq!(c, Some(ColorRgba::WHITE));
}

#[test]
fn wcag_aa_contrast_holds_across_full_hue_and_lightness_sweep() {
    for hue_step in 0..72 {
        let hue = (hue_step as f32) * 5.0;
        for &l in &[0.15_f32, 0.40, 0.65, 0.85, 0.96] {
            for &c in &[0.0_f32, 0.08, 0.22, 0.35] {
                let color = oklch_to_srgb_rgba(l, c, hue, 255);
                let pal = cover_wash_from_color(color, false);
                assert_wash_wcag_aa(pal, "hue_sweep");
            }
        }
    }
    for gray in (0..=255u8).step_by(17) {
        let pal = cover_wash_from_color(ColorRgba::rgb(gray, gray, gray), false);
        assert_wash_wcag_aa(pal, "grayscale_sweep");
    }
    for corner in [
        ColorRgba::rgb(255, 0, 0),
        ColorRgba::rgb(0, 255, 0),
        ColorRgba::rgb(0, 0, 255),
        ColorRgba::rgb(255, 255, 0),
        ColorRgba::rgb(0, 255, 255),
        ColorRgba::rgb(255, 0, 255),
    ] {
        let pal = cover_wash_from_color(corner, false);
        assert_wash_wcag_aa(pal, "rgb_corner");
    }
}

#[test]
fn decoded_image_helper_extracts_wash_palette() {
    let rgba = solid_rgba(8, 8, ColorRgba::rgb(99, 102, 241));
    let img = DecodedImage::from_rgba(8, 8, rgba).expect("decoded image");
    assert_eq!(extract_dominant_color_from_image(&img), Some(ColorRgba::rgb(99, 102, 241)));
    let pal = extract_cover_wash_from_image(&img);
    assert!(!pal.is_fallback);
    assert_eq!(pal.dominant, ColorRgba::rgb(99, 102, 241));
    assert_wash_wcag_aa(pal, "decoded_image");
}

#[test]
fn hue_bins_are_uniform_ten_degree_wedges_across_primary_and_secondary_seams() {
    let bin_of = |r: u8, g: u8, b: u8| {
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        hue_bin(r, g, b, max_c, max_c - min_c)
    };

    // Primary seams (0° red, 120° green, 240° blue): negative side sits in k-1, exact & positive in k.
    assert_eq!(bin_of(255, 0, 5), 35, "358.8° must land in [350°, 360°)");
    assert_eq!(bin_of(255, 0, 0), 0, "0° must land in [0°, 10°)");
    assert_eq!(bin_of(255, 5, 0), 0, "1.2° must land in [0°, 10°)");

    // Secondary seams (60° yellow, 180° cyan, 300° magenta): both sides stay uniform 10° wedges.
    assert_eq!(bin_of(255, 250, 0), 5, "58.8° yellow-orange -> bin 5");
    assert_eq!(bin_of(255, 255, 0), 6, "60.0° yellow -> bin 6");
    assert_eq!(bin_of(250, 255, 0), 6, "61.2° yellow-green -> bin 6");

    assert_eq!(bin_of(0, 255, 250), 17, "178.8° -> bin 17");
    assert_eq!(bin_of(0, 255, 255), 18, "180.0° cyan -> bin 18");
    assert_eq!(bin_of(0, 250, 255), 18, "181.2° -> bin 18");

    assert_eq!(bin_of(250, 0, 255), 29, "298.8° -> bin 29");
    assert_eq!(bin_of(255, 0, 255), 30, "300.0° magenta -> bin 30");
    assert_eq!(bin_of(255, 0, 250), 30, "301.2° -> bin 30");

    // Full 360° HSV perimeter sweep (1° step, S=1, V=1): every bin must receive exactly 10 samples.
    let mut counts = [0u32; HUE_BINS];
    for deg in 0..360u32 {
        let sector = deg / 60;
        let frac = ((deg % 60) * 255 + 30) / 60;
        let f = frac as u8;
        let q = (255 - frac) as u8;
        let (r, g, b) = match sector {
            0 => (255, f, 0),
            1 => (q, 255, 0),
            2 => (0, 255, f),
            3 => (0, q, 255),
            4 => (f, 0, 255),
            _ => (255, 0, q),
        };
        counts[bin_of(r, g, b)] += 1;
    }
    for (idx, &cnt) in counts.iter().enumerate() {
        assert!(
            (9..=11).contains(&cnt),
            "hue bin {idx} received {cnt} samples (expected ~10° uniform wedge); all={counts:?}"
        );
    }
}
