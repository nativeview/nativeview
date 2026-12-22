//! Compile-time `tw!` tests for Style IR v2 Slice S9 (`mix-blend-*` and `mask-*`).

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatchView};
use nativeview_style::{tw, StyleEnv, StyleSpec, ThemeValues, TypedStyle};
use nativeview_tables::tables::{
    register_core_tables, BlendMode, MaskImageKind, MaskImageRes, MaskImageView, MaskMode,
    Responsive, StyleRules, Visual,
};

fn resolve(spec: StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

fn apply(spec: StyleSpec) -> (NodeStore, NodeId) {
    register_core_tables();
    let style = resolve(spec);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    (store, n)
}

#[test]
fn tw_mix_blend_modes_cover_all_17_variants_const_packed_and_hover() {
    for (spec, expected) in [
        (tw!("mix-blend-normal"), BlendMode::Normal),
        (tw!("mix-blend-multiply"), BlendMode::Multiply),
        (tw!("mix-blend-screen"), BlendMode::Screen),
        (tw!("mix-blend-overlay"), BlendMode::Overlay),
        (tw!("mix-blend-darken"), BlendMode::Darken),
        (tw!("mix-blend-lighten"), BlendMode::Lighten),
        (tw!("mix-blend-color-dodge"), BlendMode::ColorDodge),
        (tw!("mix-blend-color-burn"), BlendMode::ColorBurn),
        (tw!("mix-blend-hard-light"), BlendMode::HardLight),
        (tw!("mix-blend-soft-light"), BlendMode::SoftLight),
        (tw!("mix-blend-difference"), BlendMode::Difference),
        (tw!("mix-blend-exclusion"), BlendMode::Exclusion),
        (tw!("mix-blend-hue"), BlendMode::Hue),
        (tw!("mix-blend-saturation"), BlendMode::Saturation),
        (tw!("mix-blend-color"), BlendMode::Color),
        (tw!("mix-blend-luminosity"), BlendMode::Luminosity),
        (tw!("mix-blend-plus-lighter"), BlendMode::PlusLighter),
    ] {
        // Pure scalar utilities compile directly to AOT StyleSpec::ConstPacked (zero runtime alloc).
        assert!(matches!(spec, StyleSpec::ConstPacked(_)), "expected ConstPacked for {expected:?}");
        let (store, n) = apply(spec);
        assert_eq!(store.row::<Visual>(n).mix_blend_mode(), expected);
    }

    // ConstStyleBuilder packs mix_blend_mode directly into StyleSpec::ConstPacked!
    const BUF: nativeview_style::ConstStyleBuilder =
        nativeview_style::ConstStyleBuilder::new().mix_blend_mode(BlendMode::Difference);
    const LEN: usize = BUF.word_len();
    const WORDS: [u32; LEN] = BUF.write_into::<LEN>();
    const PACKED: nativeview_style::ConstPackedStyle =
        nativeview_style::ConstPackedStyle::from_validated(
            &WORDS,
            BUF.layout_mask(),
            BUF.style_mask(),
            BUF.layout_ext_mask(),
            BUF.extra_mask(),
        );
    let packed_spec = StyleSpec::ConstPacked(&PACKED);
    let (pstore, pn) = apply(packed_spec);
    assert_eq!(pstore.row::<Visual>(pn).mix_blend_mode(), BlendMode::Difference);

    // Conditional hover patch lowers mix-blend-mode cleanly.
    let (mut store, n) = apply(tw!("mix-blend-normal hover:mix-blend-multiply"));
    assert_eq!(store.row::<Visual>(n).mix_blend_mode(), BlendMode::Normal);
    let rules = store
        .resource::<StyleRules>(store.row::<Responsive>(n).style_rules())
        .expect("hover rules");
    let patch_words = rules.iter().next().expect("hover rule").patch.raw_words().to_vec();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.apply_row_patch(n, RowPatchView::from_words(&patch_words).unwrap());
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(n).mix_blend_mode(), BlendMode::Multiply);
}

#[test]
fn tw_mask_utilities_lower_linear_dual_edge_radial_conic_url_mode_and_none() {
    // 1. Directional single-edge fade: mask-b-from-50% -> opaque at 50%, transparent at 100%, 180deg.
    let (store, n) = apply(tw!("mask-b-from-50%"));
    match store
        .resource::<MaskImageRes>(store.row::<Visual>(n).mask_image())
        .expect("linear mask")
    {
        MaskImageView::Linear { mode, angle_deg, stops } => {
            assert_eq!(mode, MaskMode::Alpha);
            assert!((angle_deg - 180.0).abs() < 1e-3);
            assert_eq!(stops.len(), 2);
            assert!((stops.get(0).unwrap().offset - 0.5).abs() < 1e-4);
            assert_eq!(stops.get(0).unwrap().color.a, 255);
            assert!((stops.get(1).unwrap().offset - 1.0).abs() < 1e-4);
            assert_eq!(stops.get(1).unwrap().color.a, 0);
        }
        other => panic!("expected Linear, got {other:?}"),
    }

    // 2. Dual-edge horizontal fade: mask-x-from-80% -> 4 stops (transparent -> opaque -> opaque -> transparent).
    let (store2, n2) = apply(tw!("mask-x-from-80% mask-luminance"));
    match store2
        .resource::<MaskImageRes>(store2.row::<Visual>(n2).mask_image())
        .expect("dual-edge mask")
    {
        MaskImageView::Linear { mode, angle_deg, stops } => {
            assert_eq!(mode, MaskMode::Luminance);
            assert!((angle_deg - 90.0).abs() < 1e-3);
            assert_eq!(stops.len(), 4);
            assert_eq!(stops.get(0).unwrap().color.a, 0);
            assert_eq!(stops.get(1).unwrap().color.a, 255);
            assert_eq!(stops.get(2).unwrap().color.a, 255);
            assert_eq!(stops.get(3).unwrap().color.a, 0);
        }
        other => panic!("expected Linear 4-stop, got {other:?}"),
    }

    // 3. Radial mask with custom position and stops.
    let (store3, n3) = apply(tw!("mask-radial mask-radial-at-top-left mask-radial-from-30% mask-radial-to-90%"));
    match store3
        .resource::<MaskImageRes>(store3.row::<Visual>(n3).mask_image())
        .expect("radial mask")
    {
        MaskImageView::Radial { cx, cy, stops, .. } => {
            assert!((cx - 0.0).abs() < 1e-4);
            assert!((cy - 0.0).abs() < 1e-4);
            assert_eq!(stops.len(), 2);
            assert!((stops.get(0).unwrap().offset - 0.3).abs() < 1e-4);
            assert!((stops.get(1).unwrap().offset - 0.9).abs() < 1e-4);
        }
        other => panic!("expected Radial, got {other:?}"),
    }

    // 4. Conic mask with start angle.
    let (store4, n4) = apply(tw!("mask-conic-90 mask-conic-from-20% mask-conic-to-80%"));
    match store4
        .resource::<MaskImageRes>(store4.row::<Visual>(n4).mask_image())
        .expect("conic mask")
    {
        MaskImageView::Conic { start_angle_rad, stops, .. } => {
            assert!((start_angle_rad.to_degrees() - 90.0).abs() < 1e-3);
            assert_eq!(stops.len(), 2);
            assert!((stops.get(0).unwrap().offset - 0.2).abs() < 1e-4);
            assert!((stops.get(1).unwrap().offset - 0.8).abs() < 1e-4);
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    // 5. Image URL mask + luminance mode.
    let (store5, n5) = apply(tw!("mask-[url(/assets/badge.svg)] mask-luminance"));
    match store5
        .resource::<MaskImageRes>(store5.row::<Visual>(n5).mask_image())
        .expect("image mask")
    {
        MaskImageView::Image { mode, uri } => {
            assert_eq!(mode, MaskMode::Luminance);
            assert_eq!(uri, "/assets/badge.svg");
        }
        other => panic!("expected Image, got {other:?}"),
    }

    // 6. TypedStyle merge + mask_none clears a base mask cleanly.
    let base = resolve(tw!("mask-b-from-50%"));
    let mut cleared = base.clone();
    cleared.merge(&resolve(tw!("mask-none")));
    assert_eq!(cleared.mask_image_value(), Some(None));
    let mut store6 = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n6 = {
        let mut tx = store6.tx();
        let n = tx.create();
        base.apply_to_tx(&mut tx, n);
        cleared.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    assert!(store6.row::<Visual>(n6).mask_image().is_none());
    let _ = (ColorRgba::WHITE, MaskImageKind::Image { uri: "".into() });
}
