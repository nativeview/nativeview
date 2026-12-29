//! `diff_rgba` allocates nothing on the comparison path (`[INV:bench-and-alloc-guards]`).

use std::hint::black_box;

use nativeview_golden::{
    GoldenDiffConfig, MaskRegion, RgbaImage, diff_rgba, from_premultiplied_bgra8_strided,
    from_premultiplied_rgba8_strided,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

#[test]
fn diff_rgba_720p_yiq_aa_with_two_masks_allocates_nothing() {
    assert_counts_only_this_thread();
    let (w, h) = (1280u32, 720u32);
    let mut expected = RgbaImage::new(w, h, [15, 23, 42, 255]);
    expected.fill_rect(640, 0, 1280, 720, [241, 245, 249, 255]);
    let mut actual = expected.clone();
    actual.fill_rect(640, 0, 641, 720, [128, 134, 146, 255]);
    actual.fill_rect(16, 16, 176, 48, [255, 120, 40, 200]);
    actual.fill_rect(1100, 660, 1260, 704, [56, 189, 248, 180]);
    let config = GoldenDiffConfig::cross_os_perceptual()
        .with_mask(MaskRegion::new(16, 16, 160, 32))
        .with_mask(MaskRegion::new(1100, 660, 160, 44));

    let (report, allocs) = count_allocs(|| {
        diff_rgba(black_box(expected.view()), black_box(actual.view()), black_box(&config), None).expect("diff")
    });
    assert!(
        report.passed && report.aa_ignored_pixels == 720 && report.masked_pixels == 160 * 32 + 160 * 44,
        "{report:?}"
    );
    assert_eq!(allocs, 0, "diff_rgba without a diff image must not allocate");

    let mut diff_out = RgbaImage::new(w, h, [0; 4]);
    let (report, allocs) = count_allocs(|| {
        diff_rgba(expected.view(), actual.view(), &config, Some(&mut diff_out)).expect("diff")
    });
    assert!(report.passed);
    assert_eq!(allocs, 0, "diff_rgba into a pre-sized diff image must not allocate");
}

#[test]
fn premultiplied_strided_adapters_single_output_alloc_and_zero_on_empty() {
    assert_counts_only_this_thread();
    let (w, h) = (64u32, 32u32);
    let stride = (w as usize) * 4 + 13; // non-tight stride with trailing garbage padding
    let mut bgra = vec![0xEEu8; stride * (h as usize)];
    let mut rgba = vec![0xAAu8; stride * (h as usize)];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let off = y * stride + x * 4;
            let (r, g, b, a) = match (x + y) % 4 {
                0 => (50u8, 60, 70, 0),    // transparent with non-zero channels
                1 => (12, 34, 56, 255),    // opaque identity
                2 => (240, 120, 40, 80),   // out-of-gamut channel > alpha
                _ => (64, 32, 16, 128),    // normal mid-alpha
            };
            bgra[off..off + 4].copy_from_slice(&[b, g, r, a]);
            rgba[off..off + 4].copy_from_slice(&[r, g, b, a]);
        }
    }

    let (img_bgra, bgra_allocs) = count_allocs(|| {
        from_premultiplied_bgra8_strided(w, h, stride, black_box(&bgra)).expect("bgra")
    });
    let (img_rgba, rgba_allocs) = count_allocs(|| {
        from_premultiplied_rgba8_strided(w, h, stride, black_box(&rgba)).expect("rgba")
    });
    assert_eq!(img_bgra, img_rgba);
    assert_eq!(bgra_allocs, 1, "expected exactly one output buffer allocation for BGRA");
    assert_eq!(rgba_allocs, 1, "expected exactly one output buffer allocation for RGBA");

    let (empty_bgra, empty_bgra_allocs) =
        count_allocs(|| from_premultiplied_bgra8_strided(0, 0, 0, &[]).expect("empty bgra"));
    let (empty_rgba, empty_rgba_allocs) =
        count_allocs(|| from_premultiplied_rgba8_strided(0, 0, 0, &[]).expect("empty rgba"));
    assert_eq!(empty_bgra, empty_rgba);
    assert_eq!(empty_bgra_allocs, 0, "0x0 BGRA must allocate 0 times");
    assert_eq!(empty_rgba_allocs, 0, "0x0 RGBA must allocate 0 times");
}
