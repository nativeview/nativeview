//! Checked-in golden reference workflow: `tests/goldens/*.png` compared with `assert_golden!`,
//! blessed locally via `NVE_UPDATE_GOLDENS=1` (refused under CI).
//!
//! The checked-in scene is deliberately anti-aliasing free: every edge is integer-aligned at
//! scale 1 and nothing is rounded, rotated, or text, so no pixel has fractional coverage. That
//! removes the only platform-dependent part of the software rasterizer (edge coverage), leaving
//! solid fills and src-over blends whose rounding stays within `cross_os_perceptual`'s
//! per-channel tolerance (2). The reference therefore keeps the preset's zero mismatch budget on
//! every OS instead of an invented per-OS pixel budget; AA-heavy content is covered by the
//! in-process CPU/GPU parity tests, which compare two renders on the same machine.

#![cfg(feature = "skia")]

use std::ffi::OsStr;
use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::golden::{
    GoldenArtifactDir, GoldenDiffConfig, GoldenDiffError, GoldenFileMode, GoldenFileOutcome,
    check_golden_file,
};
use nve_backend_skia::raster::PixelBuffer;
use nve_backend_skia::text::CosmicTextEngine;
use nve_backend_skia::{SkiaBackend, assert_golden};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{Layout, Visual};

const W: u32 = 120;
const H: u32 = 64;

/// Integer-aligned card with an integer border and a translucent badge (no rounded corners, no
/// text): bordered fills plus a src-over blend, with zero anti-aliased pixels.
fn render_card(card_color: Rgba) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(96.0))
            .height(Length::points(40.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0));
        tx.edit::<Visual>(card)
            .background(card_color)
            .border_color(Rgba::rgb(226, 232, 240))
            .border_width(2.0);
        let badge = tx.create();
        tx.edit::<Layout>(badge)
            .width(Length::points(32.0))
            .height(Length::points(16.0))
            .margin_left(Length::points(8.0))
            .margin_top(Length::points(8.0));
        tx.edit::<Visual>(badge)
            .background(Rgba::new(250, 204, 21, 160));
        tx.set_children(card, &[badge]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nve_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W as f32,
            height: H as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let mut fb = PixelBuffer::new_transparent_rgba(W, H);
    backend.rasterize(&mut fb, ColorRgba::TRANSPARENT);
    fb
}

#[test]
fn bordered_card_matches_checked_in_reference() {
    let render = render_card(Rgba::rgb(37, 99, 235));
    // AA-free by construction: only root, border, card and the blended badge colors exist.
    let mut colors: Vec<(u32, Option<u8>)> = (0..render.pixels().len())
        .map(|i| (render.pixels()[i], render.alpha().map(|a| a[i])))
        .collect();
    colors.sort_unstable();
    colors.dedup();
    assert_eq!(colors.len(), 4, "anti-aliased pixels crept in: {colors:?}");
    assert_golden!(
        "bordered_card_120x64",
        render,
        GoldenDiffConfig::cross_os_perceptual(),
    );
}

#[test]
fn bless_is_refused_under_ci_and_only_enabled_by_exact_opt_in() {
    let one = Some(OsStr::new("1"));
    assert_eq!(
        GoldenFileMode::from_vars(None, None),
        Ok(GoldenFileMode::Compare)
    );
    assert_eq!(
        GoldenFileMode::from_vars(Some(OsStr::new("true")), None),
        Ok(GoldenFileMode::Compare)
    );
    assert_eq!(
        GoldenFileMode::from_vars(one, None),
        Ok(GoldenFileMode::Bless)
    );
    for local in ["", "0", "false"] {
        assert_eq!(
            GoldenFileMode::from_vars(one, Some(OsStr::new(local))),
            Ok(GoldenFileMode::Bless),
            "CI={local:?}"
        );
    }
    for ci in ["true", "1", "yes"] {
        assert_eq!(
            GoldenFileMode::from_vars(one, Some(OsStr::new(ci))),
            Err(GoldenDiffError::BlessRefusedInCi),
            "CI={ci:?}"
        );
    }
}

#[test]
fn golden_file_workflow_missing_bless_match_rewrite_and_mismatch() {
    let root = std::env::temp_dir().join(format!("nve-golden-files-{}", std::process::id()));
    let reference = root.join("goldens/card.png");
    let artifact_dir = GoldenArtifactDir::new(root.join("artifacts")).expect("artifact dir");
    let cfg = GoldenDiffConfig::cross_os_perceptual();
    let check = |actual: &PixelBuffer, mode| {
        check_golden_file(&reference, actual, &cfg, mode, &artifact_dir)
    };
    let blue = render_card(Rgba::rgb(37, 99, 235));
    let red = render_card(Rgba::rgb(220, 38, 38));

    assert_eq!(
        check(&blue, GoldenFileMode::Compare),
        Err(GoldenDiffError::MissingReference(reference.clone()))
    );
    assert_eq!(
        check(&blue, GoldenFileMode::Bless),
        Ok(GoldenFileOutcome::Blessed)
    );
    let blessed_bytes = std::fs::read(&reference).expect("reference written");

    // Bless of a render that differs but stays within tolerance (one channel off by 1) compares
    // first and keeps the reference bytes: a re-bless never churns the checked-in PNG.
    let near_blue = render_card(Rgba::rgb(38, 99, 235));
    assert_ne!(near_blue.pixels(), blue.pixels(), "fixture must differ from the reference");
    assert!(matches!(
        check(&near_blue, GoldenFileMode::Bless),
        Ok(GoldenFileOutcome::Matched(report)) if report.passed
    ));
    assert_eq!(std::fs::read(&reference).expect("reference"), blessed_bytes);

    // A corrupt reference fails comparison but is repaired (not an error) when blessing.
    std::fs::write(&reference, b"\x89PNG truncated").expect("corrupt reference");
    assert!(
        check(&blue, GoldenFileMode::Compare).is_err(),
        "a corrupt reference must not compare"
    );
    assert_eq!(
        check(&blue, GoldenFileMode::Bless),
        Ok(GoldenFileOutcome::Blessed)
    );
    assert_eq!(std::fs::read(&reference).expect("reference"), blessed_bytes);

    match check(&red, GoldenFileMode::Compare) {
        Ok(GoldenFileOutcome::Mismatched { report, artifacts }) => {
            assert!(report.mismatched_pixels > 1_000, "{report:?}");
            assert!(artifacts.expected_png.is_file());
            assert!(artifacts.actual_png.is_file());
            assert!(artifacts.diff_png.as_ref().is_some_and(|p| p.is_file()));
            assert!(artifacts.actual_png.starts_with(artifact_dir.path()));
        }
        other => panic!("expected a mismatch, got {other:?}"),
    }

    // Bless of a changed render rewrites the reference, which then matches.
    assert_eq!(
        check(&red, GoldenFileMode::Bless),
        Ok(GoldenFileOutcome::Blessed)
    );
    assert_ne!(std::fs::read(&reference).expect("reference"), blessed_bytes);
    assert!(matches!(
        check(&red, GoldenFileMode::Compare),
        Ok(GoldenFileOutcome::Matched(_))
    ));
    let _ = std::fs::remove_dir_all(&root);
}
