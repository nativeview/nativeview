use std::path::PathBuf;
use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_engine::{LayoutRect, StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{Layout, TextContent, Visual};

use super::*;
use crate::SkiaBackend;
use crate::image_cache::{decode_png, encode_rgba_png};
use crate::raster::PixelBuffer;
use crate::text::CosmicTextEngine;

#[test]
fn pixel_buffer_alpha_accessors_and_write_unpremul_rgba8_round_trip() {
    let rgba = vec![
        255, 0, 0, 0, // transparent red
        0, 255, 0, 128, // semi-transparent green
        0, 0, 255, 255, // opaque blue
        12, 34, 56, 200, // translucent dark
    ];

    let mut alpha_buf = PixelBuffer::new_transparent_rgba(2, 2);
    alpha_buf.write_unpremul_rgba8(2, 2, &rgba);
    assert!(alpha_buf.has_alpha());
    assert_eq!(alpha_buf.alpha(), Some(&[0, 128, 255, 200][..]));
    assert_eq!(alpha_buf.get_rgb(0, 0), Some((255, 0, 0)));
    assert_eq!(alpha_buf.get_alpha(0, 0), Some(0));
    assert_eq!(alpha_buf.get_alpha(1, 0), Some(128));
    assert_eq!(alpha_buf.get_alpha(0, 1), Some(255));
    assert_eq!(alpha_buf.get_alpha(1, 1), Some(200));

    alpha_buf.alpha_mut().expect("mutable alpha")[0] = 64;
    assert_eq!(alpha_buf.get_alpha(0, 0), Some(64));

    let mut opaque_buf = PixelBuffer::new(2, 2);
    opaque_buf.write_unpremul_rgba8(2, 2, &rgba);
    assert!(!opaque_buf.has_alpha());
    assert_eq!(opaque_buf.alpha(), None);
    assert_eq!(opaque_buf.alpha_mut(), None);
    assert_eq!(opaque_buf.get_rgb(1, 1), Some((12, 34, 56)));
    assert_eq!(opaque_buf.get_alpha(0, 0), Some(255));
}

#[test]
fn encode_rgba_png_and_decode_png_preserve_alpha_losslessly() {
    let mut src = PixelBuffer::new_transparent_rgba(4, 3);
    src.set_rgba(0, 0, 255, 10, 20, 0);
    src.set_rgba(1, 0, 30, 200, 40, 77);
    src.set_rgba(2, 0, 50, 60, 240, 180);
    src.set_rgba(3, 0, 250, 251, 252, 255);
    src.set_rgba(2, 2, 128, 128, 128, 128);

    let png_bytes = encode_pixel_buffer_rgba_png(&src).expect("encode RGBA PNG");
    let decoded_raw = decode_png(&png_bytes).expect("decode RGBA PNG");
    assert_eq!((decoded_raw.width(), decoded_raw.height()), (4, 3));

    let roundtrip = decode_png_to_pixel_buffer(&png_bytes).expect("to PixelBuffer");
    assert!(roundtrip.has_alpha());
    let report = diff_pixel_buffers(&src, &roundtrip, &GoldenDiffConfig::strict(), None)
        .expect("strict diff");
    assert!(report.passed, "expected exact round-trip, got {report:?}");
    assert_eq!(report.mismatched_pixels, 0);
    assert_eq!(roundtrip.get_alpha(0, 0), Some(0));
    assert_eq!(roundtrip.get_alpha(1, 0), Some(77));
    assert_eq!(roundtrip.get_alpha(2, 0), Some(180));
    assert_eq!(roundtrip.get_alpha(3, 0), Some(255));

    // Also verify invalid RGBA input length fails cleanly instead of panicking.
    assert!(encode_rgba_png(4, 4, &[0u8; 10]).is_err());
    assert!(encode_rgba_png(0, 4, &[]).is_err());
}

#[test]
fn diff_pixel_buffers_rejects_dimension_mismatch_and_handles_opaque_buffers() {
    let a = PixelBuffer::new(16, 16);
    let b = PixelBuffer::new(16, 17);
    let err = diff_pixel_buffers(&a, &b, &GoldenDiffConfig::strict(), None).unwrap_err();
    assert_eq!(
        err,
        GoldenDiffError::DimensionMismatch {
            expected: (16, 16),
            actual: (16, 17)
        }
    );

    // `has_alpha == false` buffers must never index an empty alpha slice.
    let mut op1 = PixelBuffer::new(8, 8);
    op1.clear(ColorRgba::rgb(20, 40, 60));
    let mut op2 = PixelBuffer::new(8, 8);
    op2.clear(ColorRgba::rgb(20, 40, 60));
    let r_eq = diff_pixel_buffers(&op1, &op2, &GoldenDiffConfig::strict(), None).expect("eq");
    assert!(r_eq.passed);
    assert_eq!(r_eq.evaluated_pixels, 64);

    // Mixed `has_alpha == false` (treated as alpha=255) vs `has_alpha == true` (alpha=255) match.
    let mut rgba_opaque = PixelBuffer::new_transparent_rgba(8, 8);
    rgba_opaque.clear(ColorRgba::rgba(20, 40, 60, 255));
    let r_mixed =
        diff_pixel_buffers(&op1, &rgba_opaque, &GoldenDiffConfig::strict(), None).expect("mixed");
    assert!(r_mixed.passed);

    // Transparent pixel in `rgba_opaque` differs from opaque `op1`.
    rgba_opaque.set_rgba(3, 4, 20, 40, 60, 0);
    let r_alpha_diff =
        diff_pixel_buffers(&op1, &rgba_opaque, &GoldenDiffConfig::strict(), None).expect("diff");
    assert!(!r_alpha_diff.passed);
    assert_eq!(r_alpha_diff.mismatched_pixels, 1);
    assert_eq!(r_alpha_diff.max_channel_delta_seen, 255);
    assert_eq!(r_alpha_diff.diff_bbox, Some(MaskRegion::new(3, 4, 1, 1)));
}

#[test]
fn yiq_perceptual_mode_catches_alpha_diffs_on_all_colors_and_ignores_1px_aa_fringe() {
    // Alpha-only differences on black, white, and mid-gray must NEVER vanish in YIQ mode.
    for (r, g, b) in [(0u8, 0u8, 0u8), (255, 255, 255), (128, 128, 128)] {
        let mut expected = PixelBuffer::new_transparent_rgba(4, 4);
        expected.clear(ColorRgba::rgba(r, g, b, 255));
        let mut actual = expected.clone();
        actual.set_rgba(2, 2, r, g, b, 0);
        let cfg = GoldenDiffConfig::cross_os_perceptual().with_ignore_aa_edges(false);
        let report = diff_pixel_buffers(&expected, &actual, &cfg, None).expect("alpha yiq diff");
        assert!(
            !report.passed && report.mismatched_pixels == 1 && report.max_yiq_delta_seen > 0.2,
            "alpha-only diff on ({r},{g},{b}) must fail in YIQ mode: {report:?}"
        );
    }

    // Construct a sharp vertical black|white edge at x=8; a 1px AA fringe at x=8 in `actual`
    // is ignored by `ignore_aa_edges: true`, whereas a 2px shift (x=8..=9) MUST fail!
    let mut expected = PixelBuffer::new_transparent_rgba(16, 16);
    expected.fill_rect_rgba(0, 0, 8, 16, ColorRgba::BLACK);
    expected.fill_rect_rgba(8, 0, 16, 16, ColorRgba::WHITE);

    let mut aa_1px = expected.clone();
    for y in 0..16 {
        aa_1px.set_rgba(8, y, 128, 128, 128, 255);
    }
    let mut diff_buf = PixelBuffer::new_transparent_rgba(16, 16);
    let rep_aa = diff_pixel_buffers(
        &expected,
        &aa_1px,
        &GoldenDiffConfig::cross_os_perceptual(),
        Some(&mut diff_buf),
    )
    .expect("1px AA diff");
    assert!(
        rep_aa.passed && rep_aa.aa_ignored_pixels == 16 && rep_aa.mismatched_pixels == 0,
        "1px AA fringe along shared edge should be AA-ignored: {rep_aa:?}"
    );
    assert_eq!(diff_buf.get_rgb(8, 8), Some((250, 204, 21))); // yellow AA marker

    // 2px shift: pixels at x=8 and x=9 both become black; x=8 now has >=3 identical black
    // neighbors so Vyshniauskas detector rejects it as a real layout shift!
    let mut shifted_2px = expected.clone();
    shifted_2px.fill_rect_rgba(8, 0, 10, 16, ColorRgba::BLACK);
    let rep_shift = diff_pixel_buffers(
        &expected,
        &shifted_2px,
        &GoldenDiffConfig::cross_os_perceptual(),
        None,
    )
    .expect("2px shift diff");
    assert!(
        !rep_shift.passed && rep_shift.mismatched_pixels > 0,
        "2px layout shift must fail perceptual diff: {rep_shift:?}"
    );
}

#[test]
fn mask_regions_exclude_dynamic_boxes_and_from_node_tracks_live_layout() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let clock = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(100.0))
            .height(Length::points(60.0));
        let clock = tx.create();
        tx.edit::<Layout>(clock)
            .width(Length::points(20.0))
            .height(Length::points(10.0))
            .margin_left(Length::points(10.0))
            .margin_top(Length::points(5.0));
        tx.edit::<Visual>(clock).background(Rgba::rgb(255, 0, 0));
        tx.set_children(NodeId::ROOT, &[clock]);
        tx.commit_into(&mut changes);
        clock
    };
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 100.0,
            height: 60.0,
            scale_factor: 2.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mask = MaskRegion::from_node(&backend, &store, clock, 1).expect("clock mask");
    assert_eq!(mask, MaskRegion::new(19, 9, 42, 22));
    assert_eq!(
        MaskRegion::from_logical_rect(
            LayoutRect {
                x: 10.0,
                y: 5.0,
                width: 20.0,
                height: 10.0
            },
            2.0,
            1
        ),
        mask
    );

    let mut expected = PixelBuffer::new_transparent_rgba(200, 120);
    expected.clear(ColorRgba::rgb(15, 23, 42));
    let mut actual = expected.clone();
    // Mutate exclusively inside the masked region -> must pass!
    actual.fill_rect_rgba(20, 10, 60, 30, ColorRgba::rgb(250, 100, 50));

    let cfg = GoldenDiffConfig::strict().with_mask(mask);
    let mut diff_buf = PixelBuffer::new_transparent_rgba(200, 120);
    let rep_ok = diff_pixel_buffers(&expected, &actual, &cfg, Some(&mut diff_buf)).expect("masked");
    assert!(rep_ok.passed, "inside-mask diff must pass: {rep_ok:?}");
    assert_eq!(rep_ok.masked_pixels, 42 * 22);
    assert_eq!(diff_buf.get_rgb(25, 15), Some((34, 211, 238))); // cyan mask overlay

    // Mutate 1 pixel outside the mask -> must fail with exact bbox.
    actual.set_rgba(100, 80, 255, 255, 255, 255);
    let rep_fail = diff_pixel_buffers(&expected, &actual, &cfg, Some(&mut diff_buf)).expect("fail");
    assert!(!rep_fail.passed);
    assert_eq!(rep_fail.mismatched_pixels, 1);
    assert_eq!(rep_fail.diff_bbox, Some(MaskRegion::new(100, 80, 1, 1)));
    assert_eq!(diff_buf.get_rgb(100, 80), Some((255, 32, 64))); // red mismatch pixel
}

#[test]
fn golden_artifact_dir_rejects_in_tree_paths_and_writes_only_on_failure() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ws_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("workspace root");

    // In-tree paths outside `<ws_root>/target/` MUST be rejected.
    for forbidden in [
        ws_root.to_path_buf(),
        ws_root.join("foo.diff.png"),
        ws_root.join("packages/backends/skia/golden-out"),
        ws_root.join("docs/golden"),
        ws_root.join("target/../packages/escape"),
        ws_root.join("target_sneaky"),
    ] {
        assert!(
            GoldenArtifactDir::new(&forbidden).is_err(),
            "GoldenArtifactDir must reject in-tree path {}",
            forbidden.display()
        );
    }

    // `<ws_root>/target/...` and system temp dir MUST be accepted.
    assert!(GoldenArtifactDir::new(ws_root.join("target/nve-golden-dir-check")).is_ok());

    let unique = format!(
        "nve-golden-unit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    let artifact_dir = GoldenArtifactDir::new(&tmp_dir).expect("temp dir accepted");

    let mut a = PixelBuffer::new_transparent_rgba(8, 8);
    a.clear(ColorRgba::rgb(10, 20, 30));
    let b = a.clone();

    // Passing comparison writes ZERO files.
    let (rep_pass, files_pass) = compare_golden(
        "suite",
        "pass_case",
        &a,
        &b,
        &GoldenDiffConfig::strict(),
        Some(&artifact_dir),
    )
    .expect("pass assert");
    assert!(rep_pass.passed);
    assert!(files_pass.is_none());
    assert!(
        !tmp_dir.exists(),
        "passing match must not create artifact dir"
    );

    // Failing comparison writes expected, actual, and diff PNGs into temp dir.
    let mut c = a.clone();
    c.set_rgba(2, 3, 250, 20, 30, 255);
    let (rep_fail, files_fail) = compare_golden(
        "suite/unsafe",
        "../fail_case",
        &a,
        &c,
        &GoldenDiffConfig::strict(),
        Some(&artifact_dir),
    )
    .expect("fail assert");
    assert!(!rep_fail.passed);
    let written = files_fail.expect("failure artifacts written");
    assert!(written.expected_png.starts_with(artifact_dir.path()));
    assert!(written.actual_png.starts_with(artifact_dir.path()));
    let diff_path = written.diff_png.as_ref().expect("diff png written");
    assert!(diff_path.starts_with(artifact_dir.path()));

    let decoded_diff =
        decode_png_to_pixel_buffer(&std::fs::read(diff_path).expect("read diff png"))
            .expect("decode diff png");
    assert_eq!(decoded_diff.get_rgb(2, 3), Some((255, 32, 64)));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn deterministic_software_golden_without_system_fonts() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(96.0))
            .height(Length::points(40.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(37, 99, 235))
            .border_radius(8.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Golden");
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }

    let engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let mut b1 = SkiaBackend::with_layout_and_text_engine(
        nve_layout::TaffyStoreLayout::new(),
        Arc::clone(&engine),
    );
    let mut b2 =
        SkiaBackend::with_layout_and_text_engine(nve_layout::TaffyStoreLayout::new(), engine);
    let vp = Viewport {
        width: 120.0,
        height: 64.0,
        scale_factor: 1.0,
    };
    b1.set_viewport(SurfaceId::ROOT, vp);
    b2.set_viewport(SurfaceId::ROOT, vp);
    b1.commit(&store, &changes).expect("b1 commit");
    b2.commit(&store, &changes).expect("b2 commit");

    let mut fb1 = PixelBuffer::new_transparent_rgba(120, 64);
    let mut fb2 = PixelBuffer::new_transparent_rgba(120, 64);
    b1.rasterize(&mut fb1, ColorRgba::TRANSPARENT);
    b2.rasterize(&mut fb2, ColorRgba::TRANSPARENT);

    let report = diff_pixel_buffers(&fb1, &fb2, &GoldenDiffConfig::strict(), None)
        .expect("deterministic strict diff");
    assert!(
        report.passed,
        "deterministic render must match strictly: {report:?}"
    );
    let png = encode_pixel_buffer_rgba_png(&fb1).expect("encode");
    let decoded = decode_png_to_pixel_buffer(&png).expect("decode");
    let rt = diff_pixel_buffers(&fb1, &decoded, &GoldenDiffConfig::strict(), None).expect("rt");
    assert!(rt.passed);
}

#[test]
fn mismatch_budget_is_the_larger_of_absolute_and_ratio_budgets() {
    // 100x100 = 10_000 evaluated pixels; ratio 0.001 => 10-pixel relative budget.
    let mut expected = PixelBuffer::new_transparent_rgba(100, 100);
    expected.clear(ColorRgba::rgb(0, 0, 0));
    let mut actual = expected.clone();
    for x in 0..10 {
        actual.set_rgba(x, 0, 255, 255, 255, 255);
    }
    let ratio_only = GoldenDiffConfig::strict().with_max_mismatch_ratio(0.001);
    let at_budget = diff_pixel_buffers(&expected, &actual, &ratio_only, None).expect("diff");
    assert_eq!(at_budget.mismatched_pixels, 10);
    assert!(
        at_budget.passed,
        "10 mismatches fit the 10-pixel ratio budget: {at_budget:?}"
    );

    actual.set_rgba(10, 0, 255, 255, 255, 255);
    let over = diff_pixel_buffers(&expected, &actual, &ratio_only, None).expect("diff");
    assert!(!over.passed, "11 mismatches exceed both budgets: {over:?}");

    // The absolute budget alone also admits it when it is the larger one.
    let absolute = GoldenDiffConfig::strict().with_max_mismatch_pixels(11);
    assert!(
        diff_pixel_buffers(&expected, &actual, &absolute, None)
            .expect("diff")
            .passed
    );
}

#[test]
fn row_fast_path_reports_match_per_pixel_path_with_overlapping_masks_and_mixed_alpha() {
    let mut expected = PixelBuffer::new_transparent_rgba(64, 48);
    expected.clear(ColorRgba::rgb(20, 30, 40));
    let mut actual = expected.clone();
    // Changed rows (some inside masks), plus an alpha-only change.
    actual.fill_rect_rgba(5, 3, 20, 6, ColorRgba::rgb(200, 10, 10));
    actual.fill_rect_rgba(40, 30, 60, 31, ColorRgba::rgb(10, 200, 10));
    actual.set_rgba(1, 47, 20, 30, 40, 128);
    // Opaque (`has_alpha == false`) counterpart exercises the `(Some, None)` alpha arm.
    let mut opaque = PixelBuffer::new(64, 48);
    opaque.clear(ColorRgba::rgb(20, 30, 40));

    for cfg in [
        GoldenDiffConfig::strict()
            .with_mask(MaskRegion::new(0, 0, 32, 10))
            .with_mask(MaskRegion::new(16, 5, 32, 10)),
        GoldenDiffConfig::cross_os_perceptual().with_mask(MaskRegion::new(38, 28, 10, 10)),
    ] {
        for (exp, act) in [
            (&expected, &actual),
            (&expected, &opaque),
            (&opaque, &expected),
        ] {
            let fast = diff_pixel_buffers(exp, act, &cfg, None).expect("fast");
            let mut diff = PixelBuffer::new_transparent_rgba(64, 48);
            let slow = diff_pixel_buffers(exp, act, &cfg, Some(&mut diff)).expect("slow");
            assert_eq!(fast, slow, "row fast path diverged for {cfg:?}");
        }
    }
}

#[test]
fn cross_os_perceptual_rejects_small_2px_shift_and_missing_icon_at_720p() {
    let bg = ColorRgba::rgb(241, 245, 249);
    let icon = ColorRgba::rgb(37, 99, 235);
    let mut expected = PixelBuffer::new_transparent_rgba(1280, 720);
    expected.clear(bg);
    expected.fill_rect_rgba(600, 300, 624, 324, icon);
    let cfg = GoldenDiffConfig::cross_os_perceptual();

    // Identical frame passes with zero budget.
    let same = diff_pixel_buffers(&expected, &expected.clone(), &cfg, None).expect("diff");
    assert!(same.passed && same.mismatched_pixels == 0, "{same:?}");

    // A 24x24 icon moved 2px right: only the two 2px-wide uncovered/covered columns differ
    // (2 * 2 * 24 = 96 px, 0.01% of the frame), and it must still fail.
    let mut shifted = PixelBuffer::new_transparent_rgba(1280, 720);
    shifted.clear(bg);
    shifted.fill_rect_rgba(602, 300, 626, 324, icon);
    let rep = diff_pixel_buffers(&expected, &shifted, &cfg, None).expect("diff");
    assert!(
        !rep.passed,
        "2px shift of a small element must fail: {rep:?}"
    );
    assert_eq!(rep.mismatched_pixels, 96, "{rep:?}");
    assert_eq!(rep.diff_bbox, Some(MaskRegion::new(600, 300, 26, 24)));

    // A missing 30x30 icon fails too.
    let mut with_icon = expected.clone();
    with_icon.fill_rect_rgba(100, 100, 130, 130, icon);
    let rep = diff_pixel_buffers(&with_icon, &expected, &cfg, None).expect("diff");
    assert!(!rep.passed && rep.mismatched_pixels == 900, "{rep:?}");
}
