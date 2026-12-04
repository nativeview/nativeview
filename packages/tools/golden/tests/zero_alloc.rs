//! `diff_rgba` allocates nothing on the comparison path (`[INV:bench-and-alloc-guards]`).

use std::hint::black_box;

use nativeview_golden::{GoldenDiffConfig, MaskRegion, RgbaImage, diff_rgba};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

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
