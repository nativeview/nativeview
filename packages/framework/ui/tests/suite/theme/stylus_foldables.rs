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
use nativeview_reactive::{on_cleanup, LocalSignal};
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
fn compute_safe_panes_handles_flat_book_tabletop_clamping_and_edge_cases() {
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

    // Short multi-window strip with wide vertical hinge preserves Vertical orientation!
    let short_vert = DisplayFeature::vertical_hinge(384.0, 32.0, 20.0, FoldPosture::HalfOpened);
    assert_eq!(short_vert.orientation(), Some(FoldOrientation::Vertical));
    assert_eq!(
        compute_safe_panes(800.0, 20.0, short_vert, 120.0).orientation(),
        Some(FoldOrientation::Vertical)
    );

    // Raw struct-literal NaN dimensions must never bypass is_separating() / orientation().
    let nan_feat = DisplayFeature {
        bounds_x: 400.0,
        bounds_y: 300.0,
        bounds_w: f32::NAN,
        bounds_h: f32::NAN,
        kind: FoldKind::Hinge,
        posture: FoldPosture::HalfOpened,
        occluding: true,
        orientation: None,
    };
    assert!(!nan_feat.is_separating());
    assert_eq!(nan_feat.orientation(), None);
    assert!(!compute_safe_panes(800.0, 600.0, nan_feat, 120.0).is_dual());

    // min_pane_size == 0.0 must NEVER emit zero-area Dual panes when hinge covers the viewport.
    let full_cover = DisplayFeature::vertical_hinge(0.0, 800.0, 600.0, FoldPosture::HalfOpened);
    assert!(!compute_safe_panes(800.0, 600.0, full_cover, 0.0).is_dual());
    let edge_zero = DisplayFeature::vertical_hinge(0.0, 32.0, 600.0, FoldPosture::HalfOpened);
    assert!(!compute_safe_panes(800.0, 600.0, edge_zero, 0.0).is_dual());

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
    let cleanup_count = Rc::new(Cell::new(0u32));
    let cleanup_c = Rc::clone(&cleanup_count);

    let trait_store = ReactiveTraitStore::new_root(TraitStore::default());
    trait_store.update_viewport(800.0, 600.0);
    let ts_for_view = trait_store.clone();

    let feature_slot: Rc<Cell<Option<LocalSignal<DisplayFeature>>>> = Rc::new(Cell::new(None));
    let mode_slot: Rc<Cell<Option<LocalSignal<SinglePaneMode>>>> = Rc::new(Cell::new(None));
    let feature_cap = feature_slot.clone();
    let mode_cap = mode_slot.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let feature_sig = LocalSignal::new(DisplayFeature::NONE);
        let mode_sig = LocalSignal::new(SinglePaneMode::PrimaryOnly);
        feature_cap.set(Some(feature_sig));
        mode_cap.set(Some(mode_sig));
        let c1 = Rc::clone(&cleanup_c);
        on_cleanup(move || c1.set(c1.get() + 1));
        let p_view = Node::new().test_id("pane-primary").child(Text("Primary")).into_any_view();
        let s_view = Node::new().test_id("pane-secondary").child(Text("Secondary")).into_any_view();
        TraitProvider::new(
            ts_for_view.clone(),
            FoldableProvider::builder()
                .feature(feature_sig)
                .children(
                    TwoPaneFoldable::builder()
                        .single_pane_mode(mode_sig)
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
    let feature_sig = feature_slot.get().expect("feature signal");
    let mode_sig = mode_slot.get().expect("mode signal");

    let root = surface.store().find_by_test_id("foldable-root").expect("foldable-root node");
    let p_id_initial = surface.store().find_by_test_id("pane-primary").expect("pane-primary");
    let s_id_initial = surface.store().find_by_test_id("pane-secondary").expect("pane-secondary");
    let children = surface.store().children(root).to_vec();
    assert_eq!(children.len(), 3);

    // Flat posture with PrimaryOnly: hinge & secondary hidden (`Display::None`).
    assert_eq!(surface.store().try_row::<Layout>(children[1]).unwrap().display(), Display::None);
    assert_eq!(surface.store().try_row::<Layout>(children[2]).unwrap().display(), Display::None);
    assert_eq!(
        surface.store().try_row::<Interaction>(children[1]).unwrap().pointer_events(),
        Some(PointerEvents::None)
    );

    // Switch to SinglePaneMode::StackVertical -> secondary becomes visible in column without remount.
    surface.runtime().run(|| mode_sig.set(SinglePaneMode::StackVertical));
    let _ = surface.reconcile(FrameId(2));
    assert_ne!(surface.store().try_row::<Layout>(children[2]).unwrap().display(), Display::None);
    assert_eq!(surface.store().find_by_test_id("pane-primary"), Some(p_id_initial));
    assert_eq!(surface.store().find_by_test_id("pane-secondary"), Some(s_id_initial));
    assert_eq!(cleanup_count.get(), 0);

    // Zero-width vertical OLED crease + show_hinge_divider=true must NOT overflow 800 dp!
    surface.runtime().run(|| {
        feature_sig.set(DisplayFeature::fold(400.0, 0.0, 0.0, 600.0, FoldPosture::HalfOpened));
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.store().try_row::<Layout>(children[0]).unwrap().width(), Length::points(399.5));
    assert_eq!(surface.store().try_row::<Layout>(children[1]).unwrap().width(), Length::points(1.0));
    assert_eq!(surface.store().try_row::<Layout>(children[2]).unwrap().width(), Length::points(399.5));
    assert_eq!(399.5 + 1.0 + 399.5, 800.0);

    // Transition to Book mode (vertical 32 dp hinge at x=384) -> identical NodeIds, 0 cleanups!
    surface.runtime().run(|| {
        feature_sig.set(DisplayFeature::vertical_hinge(384.0, 32.0, 600.0, FoldPosture::HalfOpened));
    });
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(surface.store().find_by_test_id("pane-primary"), Some(p_id_initial));
    assert_eq!(surface.store().find_by_test_id("pane-secondary"), Some(s_id_initial));
    assert_eq!(cleanup_count.get(), 0);
    assert_eq!(surface.store().try_row::<Layout>(root).unwrap().flex_direction(), FlexDirection::Row);
    assert_eq!(surface.store().try_row::<Layout>(children[0]).unwrap().width(), Length::points(384.0));
    assert_eq!(surface.store().try_row::<Layout>(children[1]).unwrap().width(), Length::points(32.0));
    assert_eq!(surface.store().try_row::<Layout>(children[2]).unwrap().width(), Length::points(384.0));

    // Verify Web SSR renders both panes and aria-hidden hinge cleanly.
    let html = WebBackend::new().render_html(surface.store());
    assert!(html.contains("Primary") && html.contains("Secondary"));
    assert!(html.contains("aria-hidden=\"true\""));

    // Transition to Tabletop mode (horizontal 24 dp hinge at y=288) -> Column layout, identical NodeIds!
    surface.runtime().run(|| {
        feature_sig.set(DisplayFeature::horizontal_hinge(288.0, 24.0, 800.0, FoldPosture::HalfOpened));
    });
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(surface.store().find_by_test_id("pane-primary"), Some(p_id_initial));
    assert_eq!(surface.store().find_by_test_id("pane-secondary"), Some(s_id_initial));
    assert_eq!(cleanup_count.get(), 0);
    assert_eq!(surface.store().try_row::<Layout>(root).unwrap().flex_direction(), FlexDirection::Column);
    assert_eq!(surface.store().try_row::<Layout>(children[0]).unwrap().height(), Length::points(288.0));
    assert_eq!(surface.store().try_row::<Layout>(children[1]).unwrap().height(), Length::points(24.0));
    assert_eq!(surface.store().try_row::<Layout>(children[2]).unwrap().height(), Length::points(288.0));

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
fn stylus_tracker_handles_hover_coalesced_timestamps_touch_lifecycle_and_zero_allocs() {
    let mut batch = EventBatchBuf::new();
    // 0: Finger touch down BEFORE pen arrives -> TouchAccepted.
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(1_000), event: InteractionEvent::PointerDown, x: 600.0, y: 400.0, pointer_id: 10, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    // 1: Hovering stylus move (buttons=0, pressure=0.0) -> PenHover (NOT PenStroke!).
    batch.try_push_pointer_raw_ext(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(2_000), event: InteractionEvent::PointerMove, x: 100.0, y: 50.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::EMPTY }, Some(NvPointerExt {
        pressure: 0.0,
        tangential_pressure: 0.0,
        tilt_x: 10.0,
        tilt_y: 0.0,
        twist: 0.0,
        width: 1.0,
        height: 1.0,
        coalesced_count: 0,
    }), &[])
        .unwrap();
    // 2: Already-accepted finger touch (pointer_id=10) lifts while pen hovers -> MUST still be TouchAccepted!
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(3_000), event: InteractionEvent::PointerUp, x: 600.0, y: 400.0, pointer_id: 10, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    // 3: In-contact stylus stroke where final coalesced sample has `cs.timestamp == ev.timestamp` (W3C).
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
        NvPointerSample { timestamp: TimestampUs(16_000), x: 106.0, y: 50.0, pressure: 0.72, _pad: 0 },
    ];
    batch.try_push_pointer_raw_ext(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(16_000), event: InteractionEvent::PointerMove, x: 106.0, y: 50.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::EMPTY }, Some(ext), &coalesced)
        .unwrap();
    // 4: New finger touch while pen is active -> PalmRejected.
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(17_000), event: InteractionEvent::PointerDown, x: 140.0, y: 70.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    // 5: Pen up -> PenEnded.
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(20_000), event: InteractionEvent::PointerUp, x: 106.0, y: 50.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::EMPTY });
    // 6: Post-grace small finger touch -> TouchAccepted.
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(400_000), event: InteractionEvent::PointerDown, x: 110.0, y: 55.0, pointer_id: 3, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    // 7: Mouse event -> NonStylus.
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(410_000), event: InteractionEvent::PointerMove, x: 120.0, y: 60.0, pointer_id: 4, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });

    let validated = batch.as_validated();
    let mut tracker = StylusTracker::default();
    let (decisions, allocs) = count_allocs(|| {
        let mut out = [StylusEventDecision::NonStylus; 8];
        for (i, ev) in validated.iter().enumerate() {
            out[i] = tracker.ingest(&ev, 8_000);
        }
        out
    });
    assert_eq!(allocs, 0, "StylusTracker::ingest must perform 0 heap allocs");

    assert_eq!(decisions[0], StylusEventDecision::TouchAccepted);
    assert!(matches!(decisions[1], StylusEventDecision::PenHover { sample } if sample.x == 100.0));
    assert_eq!(decisions[2], StylusEventDecision::TouchAccepted, "accepted touch PointerUp must not flip to PalmRejected");
    match decisions[3] {
        StylusEventDecision::PenStroke {
            sample,
            predicted,
            coalesced_ingested,
        } => {
            assert_eq!(coalesced_ingested, 4);
            assert_eq!(sample.x, 106.0);
            let pred = predicted.expect("predicted forward sample");
            assert!((pred.x - 110.0).abs() < 0.2, "expected ~110.0, got {}", pred.x);
            assert!((pred.y - 50.0).abs() < 1e-3);
        }
        other => panic!("expected PenStroke, got {other:?}"),
    }
    assert_eq!(decisions[4], StylusEventDecision::PalmRejected);
    assert_eq!(decisions[5], StylusEventDecision::PenEnded);
    assert_eq!(decisions[6], StylusEventDecision::TouchAccepted);
    assert_eq!(decisions[7], StylusEventDecision::NonStylus);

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
