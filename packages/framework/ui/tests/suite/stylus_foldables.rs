//! Integration, zero-remount, zero-alloc, and Web SSR tests for Tier 3 `stylus-foldables`:
//! `DisplayFeature` (`TraitKey`), `compute_safe_panes`, `FoldableProvider`, `TwoPaneFoldable`,
//! and `StylusTracker` (`NvPointerExt` + coalesced `NvPointerSample` 240 Hz pipeline).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NvPointerExt, NvPointerSample,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::{ReactiveTraitStore, TraitStore};
use nativeview_reactive::LocalSignal;
use nativeview_store::Length;
use nativeview_tables::tables::{Display, FlexDirection, Interaction, Layout, PointerEvents};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    compute_safe_panes, use_display_feature, DisplayFeature, FoldKind, FoldOrientation,
    FoldPosture, FoldablePanes, FoldableProvider, FoldableRect, SinglePaneMode,
    StylusEventDecision, StylusTracker, TwoPaneFoldable, DEFAULT_MIN_FOLDABLE_PANE_DP,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, TraitProvider};

#[test]
fn compute_safe_panes_handles_flat_book_tabletop_clamping_and_narrow_fallback() {
    // Flat continuous screen -> Single full viewport.
    let single = compute_safe_panes(800.0, 600.0, DisplayFeature::NONE, DEFAULT_MIN_FOLDABLE_PANE_DP);
    assert_eq!(single, FoldablePanes::Single(FoldableRect::new(0.0, 0.0, 800.0, 600.0)));
    assert!(!single.is_dual());

    // Flat non-occluding OLED fold -> Single (does not split when unfolded).
    let flat_fold = DisplayFeature::fold(400.0, 0.0, 0.0, 600.0, FoldPosture::Flat);
    assert!(!flat_fold.is_separating());
    assert!(!compute_safe_panes(800.0, 600.0, flat_fold, 120.0).is_dual());

    // Book mode: half-opened vertical physical hinge (32 dp wide at x=384 on 800x600).
    let book_hinge = DisplayFeature::vertical_hinge(384.0, 32.0, 600.0, FoldPosture::HalfOpened);
    assert!(book_hinge.is_separating());
    let book = compute_safe_panes(800.0, 600.0, book_hinge, 120.0);
    match book {
        FoldablePanes::Dual {
            orientation,
            primary,
            secondary,
            hinge,
        } => {
            assert_eq!(orientation, FoldOrientation::Vertical);
            assert_eq!(primary, FoldableRect::new(0.0, 0.0, 384.0, 600.0));
            assert_eq!(hinge, FoldableRect::new(384.0, 0.0, 32.0, 600.0));
            assert_eq!(secondary, FoldableRect::new(416.0, 0.0, 384.0, 600.0));
            assert!(!primary.intersects(&hinge));
            assert!(!secondary.intersects(&hinge));
            assert!(!primary.intersects(&secondary));
        }
        other => panic!("expected Dual book panes, got {other:?}"),
    }

    // Tabletop mode: half-opened horizontal zero-width crease at y=300 on 800x600.
    let tabletop_fold = DisplayFeature::fold(0.0, 300.0, 800.0, 0.0, FoldPosture::HalfOpened);
    assert!(tabletop_fold.is_separating());
    let tabletop = compute_safe_panes(800.0, 600.0, tabletop_fold, 120.0);
    match tabletop {
        FoldablePanes::Dual {
            orientation,
            primary,
            secondary,
            hinge,
        } => {
            assert_eq!(orientation, FoldOrientation::Horizontal);
            assert_eq!(primary, FoldableRect::new(0.0, 0.0, 800.0, 300.0));
            assert_eq!(hinge, FoldableRect::new(0.0, 300.0, 800.0, 0.0));
            assert_eq!(secondary, FoldableRect::new(0.0, 300.0, 800.0, 300.0));
        }
        other => panic!("expected Dual tabletop panes, got {other:?}"),
    }

    // Hinge too close to viewport edge -> collapses cleanly to Single rather than tiny unusable pane.
    let edge_hinge = DisplayFeature::vertical_hinge(50.0, 20.0, 600.0, FoldPosture::HalfOpened);
    assert!(!compute_safe_panes(800.0, 600.0, edge_hinge, 120.0).is_dual());

    // Hinge outside viewport or NaN viewport -> Single, never panics or emits NaN.
    let outside = DisplayFeature::vertical_hinge(1200.0, 20.0, 600.0, FoldPosture::HalfOpened);
    assert!(!compute_safe_panes(800.0, 600.0, outside, 120.0).is_dual());
    assert_eq!(
        compute_safe_panes(f32::NAN, 600.0, book_hinge, 120.0),
        FoldablePanes::Single(FoldableRect::ZERO)
    );
    assert_eq!(DisplayFeature::NONE.kind, FoldKind::Fold);
}

#[test]
fn two_pane_foldable_switches_postures_without_remounting_panes_and_renders_web_ssr() {
    let primary_mounts = Rc::new(Cell::new(0u32));
    let secondary_mounts = Rc::new(Cell::new(0u32));
    let pm = primary_mounts.clone();
    let sm = secondary_mounts.clone();

    let trait_store = ReactiveTraitStore::new_root(TraitStore::default());
    trait_store.update_viewport(800.0, 600.0);
    let ts_for_view = trait_store.clone();

    let feature_slot: Rc<Cell<Option<LocalSignal<DisplayFeature>>>> = Rc::new(Cell::new(None));
    let feature_cap = feature_slot.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        pm.set(pm.get() + 1);
        sm.set(sm.get() + 1);
        let feature_sig = LocalSignal::new(DisplayFeature::NONE);
        feature_cap.set(Some(feature_sig));
        let p_view = Node::new().test_id("pane-primary").child(Text("Primary")).into_any_view();
        let s_view = Node::new().test_id("pane-secondary").child(Text("Secondary")).into_any_view();
        TraitProvider::new(
            ts_for_view.clone(),
            FoldableProvider::builder()
                .feature(feature_sig)
                .children(
                    TwoPaneFoldable::builder()
                        .single_pane_mode(SinglePaneMode::PrimaryOnly)
                        .show_hinge_divider(true)
                        .test_id("foldable-root")
                        .primary(p_view)
                        .secondary(s_view)
                        .build()
                        .into_any_view(),
                )
                .build()
                .into_any_view(),
        )
    });

    let _ = surface.reconcile(FrameId(1));
    assert_eq!(primary_mounts.get(), 1);
    assert_eq!(secondary_mounts.get(), 1);
    let feature_sig = feature_slot.get().expect("feature signal");

    let root = surface.store().find_by_test_id("foldable-root").expect("foldable-root node");
    let children = surface.store().children(root).to_vec();
    assert_eq!(children.len(), 3);

    // Flat posture: primary visible, hinge & secondary hidden (`Display::None`).
    assert_eq!(surface.store().try_row::<Layout>(children[1]).unwrap().display(), Display::None);
    assert_eq!(surface.store().try_row::<Layout>(children[2]).unwrap().display(), Display::None);
    assert_eq!(
        surface.store().try_row::<Interaction>(children[1]).unwrap().pointer_events(),
        Some(PointerEvents::None)
    );

    // Transition to Book mode (vertical 32 dp hinge at x=384) -> zero remounts!
    surface.runtime().run(|| {
        feature_sig.set(DisplayFeature::vertical_hinge(384.0, 32.0, 600.0, FoldPosture::HalfOpened));
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(primary_mounts.get(), 1, "folding must NOT remount primary pane");
    assert_eq!(secondary_mounts.get(), 1, "folding must NOT remount secondary pane");
    assert_eq!(
        surface.store().try_row::<Layout>(root).unwrap().flex_direction(),
        FlexDirection::Row
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[0]).unwrap().width(),
        Length::points(384.0)
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[1]).unwrap().width(),
        Length::points(32.0)
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[2]).unwrap().width(),
        Length::points(384.0)
    );
    assert_ne!(surface.store().try_row::<Layout>(children[1]).unwrap().display(), Display::None);
    assert_ne!(surface.store().try_row::<Layout>(children[2]).unwrap().display(), Display::None);

    // Verify Web SSR renders both panes and aria-hidden hinge cleanly.
    let html = WebBackend::new().render_html(surface.store());
    assert!(html.contains("Primary") && html.contains("Secondary"));
    assert!(html.contains("aria-hidden=\"true\""));

    // Transition to Tabletop mode (horizontal 24 dp hinge at y=288) -> Column layout, zero remounts!
    surface.runtime().run(|| {
        feature_sig.set(DisplayFeature::horizontal_hinge(288.0, 24.0, 800.0, FoldPosture::HalfOpened));
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(primary_mounts.get(), 1);
    assert_eq!(
        surface.store().try_row::<Layout>(root).unwrap().flex_direction(),
        FlexDirection::Column
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[0]).unwrap().height(),
        Length::points(288.0)
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[1]).unwrap().height(),
        Length::points(24.0)
    );
    assert_eq!(
        surface.store().try_row::<Layout>(children[2]).unwrap().height(),
        Length::points(288.0)
    );

    // Also verify `use_display_feature()` reads from root `ReactiveTraitStore` directly.
    let observed = Rc::new(Cell::new(DisplayFeature::NONE));
    let obs = observed.clone();
    let root_store = ReactiveTraitStore::new_root(TraitStore::default());
    let expected = DisplayFeature::vertical_hinge(400.0, 20.0, 800.0, FoldPosture::HalfOpened);
    root_store.set::<DisplayFeature>(expected);
    let mut probe_surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        TraitProvider::new(
            root_store.clone(),
            Node::new().style(move || {
                obs.set(use_display_feature());
                nativeview_style::TypedStyle::new()
            }),
        )
    });
    let _ = probe_surface.reconcile(FrameId(1));
    assert_eq!(observed.get(), expected);
}

#[test]
fn stylus_tracker_ingests_coalesced_240hz_abi_events_and_rejects_palms_with_zero_allocs() {
    let mut batch = EventBatchBuf::new();
    let ext = NvPointerExt {
        pressure: 0.72,
        tangential_pressure: 0.0,
        tilt_x: 20.0,
        tilt_y: -15.0,
        twist: 0.0,
        width: 1.0,
        height: 1.0,
        coalesced_count: 0,
    };
    let coalesced = [
        NvPointerSample { timestamp: TimestampUs(4_000), x: 100.0, y: 50.0, pressure: 0.50, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(8_000), x: 102.0, y: 50.0, pressure: 0.58, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(12_000), x: 104.0, y: 50.0, pressure: 0.65, _pad: 0 },
    ];
    batch
        .try_push_pointer_raw_ext(
            SurfaceId::new(1, 0),
            TimestampUs(16_000),
            InteractionEvent::PointerMove,
            106.0,
            50.0,
            1,
            1,
            NV_POINTER_TYPE_PEN,
            EventFlags::EMPTY,
            Some(ext),
            &coalesced,
        )
        .unwrap();
    // Simultaneous finger touch near nib -> must be PalmRejected.
    batch.push_pointer_raw(
        SurfaceId::new(1, 0),
        TimestampUs(17_000),
        InteractionEvent::PointerDown,
        140.0,
        70.0,
        2,
        1,
        NV_POINTER_TYPE_TOUCH,
        EventFlags::EMPTY,
    );
    // Pen up -> PenEnded (starts 300ms grace window).
    batch.push_pointer_raw(
        SurfaceId::new(1, 0),
        TimestampUs(20_000),
        InteractionEvent::PointerUp,
        106.0,
        50.0,
        1,
        0,
        NV_POINTER_TYPE_PEN,
        EventFlags::EMPTY,
    );
    // Post-grace small finger touch -> TouchAccepted.
    batch.push_pointer_raw(
        SurfaceId::new(1, 0),
        TimestampUs(400_000),
        InteractionEvent::PointerDown,
        110.0,
        55.0,
        3,
        1,
        NV_POINTER_TYPE_TOUCH,
        EventFlags::EMPTY,
    );
    // Mouse event -> NonStylus.
    batch.push_pointer_raw(
        SurfaceId::new(1, 0),
        TimestampUs(410_000),
        InteractionEvent::PointerMove,
        120.0,
        60.0,
        4,
        0,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );

    let validated = batch.as_validated();
    let mut tracker = StylusTracker::default();
    let (decisions, allocs) = count_allocs(|| {
        let mut out = [StylusEventDecision::NonStylus; 5];
        for (i, ev) in validated.iter().enumerate() {
            out[i] = tracker.ingest(&ev, 8_000);
        }
        out
    });
    assert_eq!(allocs, 0, "StylusTracker::ingest must perform 0 heap allocs");

    match decisions[0] {
        StylusEventDecision::PenStroke {
            sample,
            predicted,
            coalesced_ingested,
        } => {
            assert_eq!(coalesced_ingested, 3);
            assert_eq!(sample.x, 106.0);
            let pred = predicted.expect("predicted forward sample");
            // 2 dp per 4 ms = 500 dp/s -> 8 ms ahead = +4 dp -> ~110 dp!
            assert!((pred.x - 110.0).abs() < 0.2, "expected ~110.0, got {}", pred.x);
            assert!((pred.y - 50.0).abs() < 1e-3);
        }
        other => panic!("expected PenStroke, got {other:?}"),
    }
    assert_eq!(decisions[1], StylusEventDecision::PalmRejected);
    assert_eq!(decisions[2], StylusEventDecision::PenEnded);
    assert_eq!(decisions[3], StylusEventDecision::TouchAccepted);
    assert_eq!(decisions[4], StylusEventDecision::NonStylus);

    // Zero-alloc check for compute_safe_panes across 1,000 cycles.
    let hinge = DisplayFeature::vertical_hinge(384.0, 32.0, 600.0, FoldPosture::HalfOpened);
    let (dual_count, pane_allocs) = count_allocs(|| {
        let mut n = 0usize;
        for _ in 0..1_000 {
            if compute_safe_panes(800.0, 600.0, hinge, 120.0).is_dual() {
                n += 1;
            }
        }
        n
    });
    assert_eq!(pane_allocs, 0);
    assert_eq!(dual_count, 1_000);
}
