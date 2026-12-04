//! `diff_rgba` semantics: strict/YIQ modes, alpha, anti-aliasing, masks, budgets, strided views.

use nativeview_golden::{GoldenDiffConfig, GoldenDiffError, MaskRegion, RgbaImage, RgbaView, diff_rgba};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

fn solid(w: u32, h: u32, px: [u8; 4]) -> RgbaImage {
    RgbaImage::new(w, h, px)
}

fn diff(e: &RgbaImage, a: &RgbaImage, cfg: &GoldenDiffConfig) -> nativeview_golden::GoldenDiffReport {
    diff_rgba(e.view(), a.view(), cfg, None).expect("diff")
}

#[test]
fn dimension_mismatch_and_invalid_views_are_errors() {
    let err = diff_rgba(solid(16, 16, BLACK).view(), solid(16, 17, BLACK).view(), &GoldenDiffConfig::strict(), None)
        .unwrap_err();
    assert_eq!(err, GoldenDiffError::DimensionMismatch { expected: (16, 16), actual: (16, 17) });
    assert!(RgbaView::new(2, 2, 7, &[0; 64]).is_err(), "stride below width * 4");
    assert!(RgbaView::new(2, 2, 12, &[0; 19]).is_err(), "last row out of bounds");
    assert!(RgbaView::new(2, 2, 12, &[0; 20]).is_ok(), "last row needs only width * 4 bytes");
    assert!(RgbaView::new(0, 0, 0, &[]).is_ok());
    assert!(RgbaView::new(u32::MAX, 2, usize::MAX, &[]).is_err(), "overflow");
    assert!(RgbaImage::from_rgba(4, 4, vec![0; 10]).is_err());
}

#[test]
fn strided_views_compare_like_tight_ones_and_ignore_padding() {
    let tight = solid(3, 2, [10, 20, 30, 255]);
    // Same pixels with 5 bytes of garbage padding per row.
    let mut padded = Vec::new();
    for y in 0..2 {
        padded.extend_from_slice(tight.view().row(y));
        padded.extend_from_slice(&[y as u8 + 1; 5]);
    }
    let view = RgbaView::new(3, 2, 17, &padded).expect("padded view");
    let report = diff_rgba(tight.view(), view, &GoldenDiffConfig::strict(), None).expect("diff");
    assert!(report.passed && report.evaluated_pixels == 6, "{report:?}");
    padded[17 + 4] = 99; // row 1, pixel 1, red
    let view = RgbaView::new(3, 2, 17, &padded).expect("padded view");
    let report = diff_rgba(tight.view(), view, &GoldenDiffConfig::strict(), None).expect("diff");
    assert_eq!(report.diff_bbox, Some(MaskRegion::new(1, 1, 1, 1)));
}

#[test]
fn empty_images_pass_and_alpha_only_differences_fail_strict() {
    let report = diff(&solid(0, 0, BLACK), &solid(0, 0, BLACK), &GoldenDiffConfig::strict());
    assert!(report.passed && report.total_pixels == 0 && report.diff_bbox.is_none());

    let opaque = solid(8, 8, [20, 40, 60, 255]);
    let mut holed = opaque.clone();
    holed.set_pixel(3, 4, [20, 40, 60, 0]);
    let report = diff(&opaque, &holed, &GoldenDiffConfig::strict());
    assert!(!report.passed);
    assert_eq!((report.mismatched_pixels, report.max_channel_delta_seen), (1, 255));
    assert_eq!(report.diff_bbox, Some(MaskRegion::new(3, 4, 1, 1)));
}

#[test]
fn yiq_mode_catches_alpha_diffs_on_all_colors_and_ignores_1px_aa_fringe() {
    for rgb in [[0u8, 0, 0], [255, 255, 255], [128, 128, 128]] {
        let expected = solid(4, 4, [rgb[0], rgb[1], rgb[2], 255]);
        let mut actual = expected.clone();
        actual.set_pixel(2, 2, [rgb[0], rgb[1], rgb[2], 0]);
        let cfg = GoldenDiffConfig::cross_os_perceptual().with_ignore_aa_edges(false);
        let report = diff(&expected, &actual, &cfg);
        assert!(
            !report.passed && report.mismatched_pixels == 1 && report.max_yiq_delta_seen > 0.2,
            "alpha-only diff on {rgb:?} must fail in YIQ mode: {report:?}"
        );
    }

    // Sharp black|white edge at x=8: a 1px gray fringe is ignored, a 2px shift is not.
    let mut expected = solid(16, 16, BLACK);
    expected.fill_rect(8, 0, 16, 16, WHITE);
    let mut aa_1px = expected.clone();
    aa_1px.fill_rect(8, 0, 9, 16, [128, 128, 128, 255]);
    let mut diff_img = solid(1, 1, BLACK);
    let rep = diff_rgba(expected.view(), aa_1px.view(), &GoldenDiffConfig::cross_os_perceptual(), Some(&mut diff_img))
        .expect("diff");
    assert!(rep.passed && rep.aa_ignored_pixels == 16 && rep.mismatched_pixels == 0, "{rep:?}");
    assert_eq!((diff_img.width(), diff_img.height()), (16, 16), "diff image reshaped");
    assert_eq!(diff_img.pixel(8, 8), Some([250, 204, 21, 255]), "yellow AA marker");

    let mut shifted = expected.clone();
    shifted.fill_rect(8, 0, 10, 16, BLACK);
    let rep = diff(&expected, &shifted, &GoldenDiffConfig::cross_os_perceptual());
    assert!(!rep.passed && rep.mismatched_pixels > 0, "2px shift must fail: {rep:?}");
}

#[test]
fn masks_exclude_regions_and_from_logical_inflates_physical_pixels() {
    let mask = MaskRegion::from_logical(10.0, 5.0, 20.0, 10.0, 2.0, 1);
    assert_eq!(mask, MaskRegion::new(19, 9, 42, 22));
    assert_eq!(MaskRegion::from_logical(0.0, 0.0, 10.0, 10.0, f32::NAN, 0), MaskRegion::new(0, 0, 10, 10));
    assert!(MaskRegion::from_logical(f32::INFINITY, 0.0, 1.0, 1.0, 1.0, 0).is_empty());
    assert!(MaskRegion::from_logical(0.0, 0.0, 0.0, 1.0, 1.0, 4).is_empty());
    assert_eq!(MaskRegion::from_logical(-3.0, -3.0, 4.0, 4.0, 1.0, 2), MaskRegion::new(0, 0, 3, 3));

    let expected = solid(200, 120, [15, 23, 42, 255]);
    let mut actual = expected.clone();
    actual.fill_rect(20, 10, 60, 30, [250, 100, 50, 255]);
    let cfg = GoldenDiffConfig::strict().with_mask(mask);
    let mut diff_img = solid(200, 120, BLACK);
    let ok = diff_rgba(expected.view(), actual.view(), &cfg, Some(&mut diff_img)).expect("diff");
    assert!(ok.passed, "inside-mask diff must pass: {ok:?}");
    assert_eq!(ok.masked_pixels, 42 * 22);
    assert_eq!(diff_img.pixel(25, 15), Some([34, 211, 238, 255]), "cyan mask overlay");

    actual.set_pixel(100, 80, WHITE);
    let fail = diff_rgba(expected.view(), actual.view(), &cfg, Some(&mut diff_img)).expect("diff");
    assert!(!fail.passed);
    assert_eq!(fail.diff_bbox, Some(MaskRegion::new(100, 80, 1, 1)));
    assert_eq!(diff_img.pixel(100, 80), Some([255, 32, 64, 255]), "red mismatch");
}

#[test]
fn mismatch_budget_is_the_larger_of_absolute_and_ratio_budgets() {
    let expected = solid(100, 100, BLACK);
    let mut actual = expected.clone();
    actual.fill_rect(0, 0, 10, 1, WHITE);
    let ratio_only = GoldenDiffConfig::strict().with_max_mismatch_ratio(0.001);
    let at_budget = diff(&expected, &actual, &ratio_only);
    assert!(at_budget.passed && at_budget.mismatched_pixels == 10, "{at_budget:?}");
    actual.set_pixel(10, 0, WHITE);
    assert!(!diff(&expected, &actual, &ratio_only).passed);
    assert!(diff(&expected, &actual, &GoldenDiffConfig::strict().with_max_mismatch_pixels(11)).passed);
}

#[test]
fn row_fast_path_reports_match_the_per_pixel_path() {
    let expected = solid(64, 48, [20, 30, 40, 255]);
    let mut actual = expected.clone();
    actual.fill_rect(5, 3, 20, 6, [200, 10, 10, 255]);
    actual.fill_rect(40, 30, 60, 31, [10, 200, 10, 255]);
    actual.set_pixel(1, 47, [20, 30, 40, 128]);
    for cfg in [
        GoldenDiffConfig::strict()
            .with_mask(MaskRegion::new(0, 0, 32, 10))
            .with_mask(MaskRegion::new(16, 5, 32, 10)),
        GoldenDiffConfig::cross_os_perceptual().with_mask(MaskRegion::new(38, 28, 10, 10)),
    ] {
        for (e, a) in [(&expected, &actual), (&actual, &expected), (&expected, &expected)] {
            let fast = diff(e, a, &cfg);
            let mut img = solid(64, 48, BLACK);
            let slow = diff_rgba(e.view(), a.view(), &cfg, Some(&mut img)).expect("slow");
            assert_eq!(fast, slow, "row fast path diverged for {cfg:?}");
        }
    }
}

#[test]
fn cross_os_perceptual_rejects_small_2px_shift_and_missing_icon_at_720p() {
    let (bg, icon) = ([241, 245, 249, 255], [37, 99, 235, 255]);
    let mut expected = solid(1280, 720, bg);
    expected.fill_rect(600, 300, 624, 324, icon);
    let cfg = GoldenDiffConfig::cross_os_perceptual();
    let same = diff(&expected, &expected.clone(), &cfg);
    assert!(same.passed && same.mismatched_pixels == 0, "{same:?}");

    let mut shifted = solid(1280, 720, bg);
    shifted.fill_rect(602, 300, 626, 324, icon);
    let rep = diff(&expected, &shifted, &cfg);
    assert!(!rep.passed, "2px shift of a small element must fail: {rep:?}");
    assert_eq!(rep.mismatched_pixels, 96, "{rep:?}");
    assert_eq!(rep.diff_bbox, Some(MaskRegion::new(600, 300, 26, 24)));

    let mut with_icon = expected.clone();
    with_icon.fill_rect(100, 100, 130, 130, icon);
    let rep = diff(&with_icon, &expected, &cfg);
    assert!(!rep.passed && rep.mismatched_pixels == 900, "{rep:?}");
}
