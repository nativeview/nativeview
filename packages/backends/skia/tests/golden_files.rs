//! Checked-in golden reference workflow: `tests/goldens/*.png` compared with
//! `assert_golden_file`, blessed via `NVE_UPDATE_GOLDENS=1`.

#![cfg(feature = "skia")]

use std::path::PathBuf;
use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::SkiaBackend;
use nve_backend_skia::golden::{
    GoldenArtifactDir, GoldenDiffConfig, GoldenDiffError, GoldenFileMode, GoldenFileOutcome,
    assert_golden_file, check_golden_file,
};
use nve_backend_skia::raster::PixelBuffer;
use nve_backend_skia::text::CosmicTextEngine;
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{Layout, Visual};

const W: u32 = 120;
const H: u32 = 64;

fn goldens_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens")
}

/// Text-free scene (no font differences across OSes): a bordered rounded card on a dark root.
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
            .border_radius(10.0);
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
fn rounded_card_matches_checked_in_reference() {
    assert_golden_file(
        &goldens_dir().join("rounded_card_120x64.png"),
        &render_card(Rgba::rgb(37, 99, 235)),
        &GoldenDiffConfig::cross_os_perceptual(),
    );
}

#[test]
fn golden_file_workflow_missing_bless_match_and_mismatch() {
    let root = std::env::temp_dir().join(format!("nve-golden-files-{}", std::process::id()));
    let reference = root.join("goldens/card.png");
    let artifact_dir = GoldenArtifactDir::new(root.join("artifacts")).expect("artifact dir");
    let cfg = GoldenDiffConfig::cross_os_perceptual();
    let blue = render_card(Rgba::rgb(37, 99, 235));

    assert_eq!(
        check_golden_file(
            &reference,
            &blue,
            &cfg,
            GoldenFileMode::Compare,
            &artifact_dir
        ),
        Err(GoldenDiffError::MissingReference(reference.clone()))
    );
    assert_eq!(
        check_golden_file(
            &reference,
            &blue,
            &cfg,
            GoldenFileMode::Bless,
            &artifact_dir
        ),
        Ok(GoldenFileOutcome::Blessed)
    );
    assert!(reference.is_file());
    assert!(matches!(
        check_golden_file(&reference, &blue, &cfg, GoldenFileMode::Compare, &artifact_dir),
        Ok(GoldenFileOutcome::Matched(report)) if report.mismatched_pixels == 0
    ));

    let red = render_card(Rgba::rgb(220, 38, 38));
    match check_golden_file(
        &reference,
        &red,
        &cfg,
        GoldenFileMode::Compare,
        &artifact_dir,
    ) {
        Ok(GoldenFileOutcome::Mismatched { report, artifacts }) => {
            assert!(report.mismatched_pixels > 1_000, "{report:?}");
            assert!(artifacts.expected_png.is_file());
            assert!(artifacts.actual_png.is_file());
            assert!(artifacts.diff_png.as_ref().is_some_and(|p| p.is_file()));
            assert!(artifacts.actual_png.starts_with(artifact_dir.path()));
        }
        other => panic!("expected a mismatch, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&root);
}
