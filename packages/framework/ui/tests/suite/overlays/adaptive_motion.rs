//! Integration, zero-allocation, and live Skia visual tests for Wave 12E-2 — size- and
//! distance-aware adaptive durations and `VisitDecayContext` wired across `Popover`,
//! `DropdownMenu`, `HoverCard`, `Tooltip`, and `ContextMenu`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{
    HostToolkit, ReactiveTraitStore, ReducedMotion, TraitOverrides, TraitStore,
};
use nativeview_reactive::{CopyProp, Signal};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Transform, Visual};
use nativeview_test_support::measure_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ReactiveSurface, Text, TraitProvider, TraitScope, view};

#[test]
fn all_overlay_components_wire_ambient_adaptive_durations_and_visit_decay_end_to_end() {
    let store = MemoryVisitStore::default();
    let policy = VisitDecayPolicy::new(1, 2);

    let pop_open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dd_open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let hc_open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let tip_open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));

    let (pop_cap, dd_cap, hc_cap, tip_cap) = (
        Rc::clone(&pop_open_slot),
        Rc::clone(&dd_open_slot),
        Rc::clone(&hc_open_slot),
        Rc::clone(&tip_open_slot),
    );
    let store_in = store.clone();
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let traits_cap = Rc::clone(&traits_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        provide_visit_decay(VisitDecayContext::new(store_in.clone(), policy));

        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
        *traits_cap.borrow_mut() = Some(traits.clone());

        let pop_open = Signal::new(false);
        let dd_open = Signal::new(false);
        let hc_open = Signal::new(false);
        let tip_open = Signal::new(false);
        pop_cap.set(Some(pop_open));
        dd_cap.set(Some(dd_open));
        hc_cap.set(Some(hc_open));
        tip_cap.set(Some(tip_open));

        let menu_items = vec![
            MenuItem::new("edit", "Edit"),
            MenuItem::new("copy", "Duplicate"),
            MenuItem::new("delete", "Delete").destructive(true),
        ];
        let cm_items = menu_items.clone();

        TraitProvider::new(
            traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Popover(
                        open: pop_open,
                        trigger_label: "Open Popover",
                        overlay_size: Size::new(460.0, 340.0),
                        test_id: "adapt-pop",
                    ) {
                        Text("Large popover body")
                    }
                    DropdownMenu(
                        open: dd_open,
                        trigger_label: "Actions",
                        items: menu_items,
                        overlay_size: Size::new(220.0, 180.0),
                        test_id: "adapt-dd",
                    )
                    HoverCard(
                        trigger: AnyView::new(Text("Hover target")),
                        open: hc_open,
                        overlay_size: Size::new(300.0, 180.0),
                        test_id: "adapt-hc",
                    ) {
                        Text("Hover card body")
                    }
                    Tooltip(
                        content: "Copy",
                        open: tip_open,
                        overlay_size: Size::new(72.0, 28.0),
                        test_id: "adapt-tip",
                    ) {
                        Text("Tip trigger")
                    }
                    ContextMenu(
                        items: cm_items,
                        presentation: PresentationPolicy::CUSTOM,
                        overlay_size: Size::new(210.0, 150.0),
                        test_id: "adapt-cm",
                    ) {
                        Text("Right-click target")
                    }
                }
            },
        )
    });

    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut ts = 100u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let traits = traits_slot.borrow().clone().unwrap();
    let (pop_open, dd_open, hc_open, tip_open) = (
        pop_open_slot.get().unwrap(),
        dd_open_slot.get().unwrap(),
        hc_open_slot.get().unwrap(),
        tip_open_slot.get().unwrap(),
    );

    for id in ["adapt-pop", "adapt-dd", "adapt-hc", "adapt-tip", "adapt-cm"] {
        assert_eq!(store.load(id), Some(0), "closed overlay {id} must not record a visit");
    }

    let open_cm = |s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64, t: &mut u64| {
        let cm_trigger = s.store().find_by_test_id("adapt-cm-trigger").unwrap();
        let mut ev = EventBatchBuf::new();
        *t += 10;
        ev.push_context_menu(SurfaceId::ROOT, cm_trigger, TimestampUs(*t), 120.0, 80.0);
        s.dispatch_events(ev.as_validated());
        *f += 1;
        s.commit_to(FrameId(*f), h).unwrap();
    };
    let close_cm = |s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64, t: &mut u64| {
        let cm_menu = s.store().find_by_test_id("adapt-cm-menu").unwrap();
        let mut ev = EventBatchBuf::new();
        *t += 10;
        ev.push_custom_with_flags(
            SurfaceId::ROOT,
            cm_menu,
            TimestampUs(*t),
            "close",
            &[],
            EventFlags::NO_BUBBLE,
        );
        s.dispatch_events(ev.as_validated());
        *f += 1;
        s.commit_to(FrameId(*f), h).unwrap();
    };

    // Visit 1 open across all 5 overlays under HostToolkit::Skia -> enters animated (opacity < 1, scale < 1).
    surface.run_in_runtime(|| {
        pop_open.set(true);
        dd_open.set(true);
        hc_open.set(true);
        tip_open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    open_cm(&mut surface, &mut headless, &mut frame, &mut ts);

    for (surface_key, content_tid) in [
        ("adapt-pop", "adapt-pop-content"),
        ("adapt-dd", "adapt-dd-menu"),
        ("adapt-hc", "adapt-hc-content"),
        ("adapt-tip", "adapt-tip-bubble"),
        ("adapt-cm", "adapt-cm-menu"),
    ] {
        assert_eq!(store.load(surface_key), Some(1), "visit 1 must be recorded for {surface_key}");
        let node = surface
            .store()
            .find_by_test_id(content_tid)
            .unwrap_or_else(|| panic!("expected mounted overlay {content_tid}"));
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        let tr = surface.store().try_row::<Transform>(node).unwrap();
        assert!(
            vis.opacity() < 0.05 && tr.scale_x() < 0.99,
            "{content_tid} visit 1 under Skia must start entering animation, got opacity={} scale={}",
            vis.opacity(),
            tr.scale_x()
        );
    }

    // Close Visit 1 cleanly (snapped via ReducedMotion for synchronous unmount in test).
    surface.run_in_runtime(|| {
        traits.set::<ReducedMotion>(true);
        pop_open.set(false);
        dd_open.set(false);
        hc_open.set(false);
        tip_open.set(false);
    });
    close_cm(&mut surface, &mut headless, &mut frame, &mut ts);
    surface.run_in_runtime(|| traits.set::<ReducedMotion>(false));

    // Visit 2: still within drop_after_visits = 2.
    surface.run_in_runtime(|| {
        pop_open.set(true);
        dd_open.set(true);
        hc_open.set(true);
        tip_open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    open_cm(&mut surface, &mut headless, &mut frame, &mut ts);
    for id in ["adapt-pop", "adapt-dd", "adapt-hc", "adapt-tip", "adapt-cm"] {
        assert_eq!(store.load(id), Some(2));
    }

    surface.run_in_runtime(|| {
        traits.set::<ReducedMotion>(true);
        pop_open.set(false);
        dd_open.set(false);
        hc_open.set(false);
        tip_open.set(false);
    });
    close_cm(&mut surface, &mut headless, &mut frame, &mut ts);
    surface.run_in_runtime(|| traits.set::<ReducedMotion>(false));

    // Visit 3 (> drop_after_visits = 2): MUST snap open immediately (opacity == 1.0, scale == 1.0)
    // across ALL 5 overlays while HostToolkit::Skia and ReducedMotion == false!
    surface.run_in_runtime(|| {
        pop_open.set(true);
        dd_open.set(true);
        hc_open.set(true);
        tip_open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    open_cm(&mut surface, &mut headless, &mut frame, &mut ts);

    for (surface_key, content_tid) in [
        ("adapt-pop", "adapt-pop-content"),
        ("adapt-dd", "adapt-dd-menu"),
        ("adapt-hc", "adapt-hc-content"),
        ("adapt-tip", "adapt-tip-bubble"),
        ("adapt-cm", "adapt-cm-menu"),
    ] {
        assert_eq!(store.load(surface_key), Some(3));
        let node = surface.store().find_by_test_id(content_tid).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        let tr = surface.store().try_row::<Transform>(node).unwrap();
        assert_eq!(
            (vis.opacity(), tr.scale_x(), tr.translate_x(), tr.translate_y()),
            (1.0, 1.0, 0.0, 0.0),
            "{content_tid} past drop_after_visits must snap instantaneously with zero min_ms revival"
        );
    }

    // Closing past drop_after_visits must ALSO unmount immediately on frame 1!
    surface.run_in_runtime(|| {
        pop_open.set(false);
        dd_open.set(false);
        hc_open.set(false);
        tip_open.set(false);
    });
    close_cm(&mut surface, &mut headless, &mut frame, &mut ts);
    for content_tid in [
        "adapt-pop-content",
        "adapt-dd-menu",
        "adapt-hc-content",
        "adapt-tip-bubble",
        "adapt-cm-menu",
    ] {
        assert!(
            surface.store().find_by_test_id(content_tid).is_none(),
            "{content_tid} past drop_after_visits must unmount immediately on close"
        );
    }
}

#[test]
fn per_overlay_motion_config_prop_overrides_ambient_and_hook_reports_distinct_sizes() {
    let custom_spec = AdaptiveDurationSpec {
        min_ms: 140,
        max_ms: 340,
        ..AdaptiveDurationSpec::OVERLAY
    };
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let tip_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let pop_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let custom_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let (oc, tc, pc, cc) = (
        Rc::clone(&open_slot),
        Rc::clone(&tip_slot),
        Rc::clone(&pop_slot),
        Rc::clone(&custom_slot),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let open = Signal::new(false);
        oc.set(Some(open));
        let open_prop = CopyProp::from_derived(move || open.get());
        let tip = use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::TOOLTIP)
                .geometry(|| Some(OverlayGeometry::from_size(80.0, 28.0))),
        );
        let pop = use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
                .geometry(|| Some(OverlayGeometry::from_size(460.0, 360.0).with_travel(0.0, 80.0))),
        );
        let custom = use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD.with_adaptive(custom_spec))
                .geometry(|| Some(OverlayGeometry::from_size(600.0, 500.0).with_travel(300.0, 0.0))),
        );
        tc.set(Some(tip));
        pc.set(Some(pop));
        cc.set(Some(custom));
        TraitScope::new(
            TraitOverrides::new()
                .with::<HostToolkit>(HostToolkit::Headless)
                .with::<ReducedMotion>(false),
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Popover(
                        open: open,
                        trigger_label: "Custom",
                        motion_config: OverlayMotionConfig::STANDARD.with_adaptive(custom_spec),
                        test_id: "custom-pop",
                    ) { Text("Body") }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let open = open_slot.get().unwrap();
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let (tip_enter, tip_exit) = surface.run_in_runtime(|| tip_slot.get().unwrap().resolved_durations());
    let (pop_enter, pop_exit) = surface.run_in_runtime(|| pop_slot.get().unwrap().resolved_durations());
    let (custom_enter, _) = surface.run_in_runtime(|| custom_slot.get().unwrap().resolved_durations());

    assert!(tip_enter >= 120.0 && tip_enter < pop_enter && pop_enter <= 300.0);
    assert!(tip_exit <= pop_exit && pop_exit < pop_enter);
    assert_eq!(custom_enter, 340.0, "per-config adaptive spec must override ambient spec");
}

#[test]
fn adaptive_set_open_with_timing_and_steady_state_ticks_are_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        let init = OverlayMotionState::new(true, OverlayMotionConfig::ADAPTIVE_STANDARD)
            .frame(Placement::BottomStart, false);
        OverlayMotionState::write_frame_tables(&mut tx, n, &init);
        tx.commit_into(&mut changes);
        n
    };

    let policy = VisitDecayPolicy::new(1, 8);
    let geoms = [
        OverlayGeometry::from_size(80.0, 28.0),
        OverlayGeometry::from_size(220.0, 180.0).with_travel(0.0, 24.0),
        OverlayGeometry::from_size(460.0, 340.0).with_travel(40.0, 120.0),
    ];
    let mut st = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_STANDARD);

    let ((), stats) = measure_allocs(|| {
        for cycle in 0..24u32 {
            let visit = policy.resolve((cycle % 6) + 1, MotionPreference::Full);
            let geom = geoms[(cycle as usize) % geoms.len()];
            let morph = (cycle % 3 == 0).then_some((-96.0, 0.0));
            let t0 = f64::from(cycle) * 1_000.0;
            let _ = st.set_open_with_timing(
                true,
                morph.is_some(),
                morph,
                geom,
                Some(visit),
                Some(AdaptiveDurationSpec::OVERLAY),
                true,
                t0,
            );
            for step_i in 0..8 {
                let mut tx = store.tx();
                let _ = st.step(16.0);
                let f = st.frame(Placement::BottomStart, step_i % 2 == 1);
                OverlayMotionState::write_frame_tables(&mut tx, node, &f);
                tx.commit_into(&mut changes);
            }
            let _ = st.set_open_with_timing(
                false,
                false,
                None,
                OverlayGeometry::ZERO,
                Some(visit),
                Some(AdaptiveDurationSpec::OVERLAY),
                true,
                t0 + 130.0,
            );
            for _ in 0..10 {
                let mut tx = store.tx();
                let _ = st.step(16.0);
                let f = st.frame(Placement::BottomStart, false);
                OverlayMotionState::write_frame_tables(&mut tx, node, &f);
                tx.commit_into(&mut changes);
            }
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "set_open_with_timing, step, frame, and write_frame_tables under adaptive + VisitDecay must be strictly 0-alloc"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_live_adaptive_overlay_motion_renders_distinct_curves_reversal_and_reduced_motion() {
    use std::sync::Arc;
    use std::task::Waker;
    use std::time::Duration;

    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::text::CosmicTextEngine;
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport as EngineViewport};

    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let pop_open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let (oc, pc, tc) = (
        Rc::clone(&open_slot),
        Rc::clone(&pop_open_slot),
        Rc::clone(&traits_slot),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
        *tc.borrow_mut() = Some(traits.clone());
        let tip_open = Signal::new(false);
        let pop_open = Signal::new(false);
        oc.set(Some(tip_open));
        pc.set(Some(pop_open));
        TraitProvider::new(
            traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Node(style: TypedStyle::row().padding(40.0).gap(140.0).width_px(760.0).height_px(440.0).bg(ColorRgba::rgb(246, 247, 250))) {
                        Tooltip(
                            content: "Copy",
                            open: tip_open,
                            overlay_size: Size::new(72.0, 28.0),
                            position_options: PositionOptions::new(Placement::BottomStart).with_offset(8.0),
                            test_id: "vis-tip",
                        ) {
                            Button(label: "Copy")
                        }
                        Popover(
                            open: pop_open,
                            trigger_label: "Workspace Settings",
                            overlay_size: Size::new(360.0, 250.0),
                            placement: Placement::BottomStart,
                            test_id: "vis-pop",
                        ) {
                            Node(style: TypedStyle::col().width_px(360.0).height_px(250.0).padding(16.0).gap(8.0)) {
                                Text("Workspace Preferences")
                                Text("Size- and distance-aware adaptive overlay motion.")
                            }
                        }
                    }
                }
            },
        )
    });

    let mut skia = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        EngineViewport {
            width: 760.0,
            height: 440.0,
            scale_factor: 1.0,
        },
    );
    let mut pixels = PixelBuffer::new(760, 440);
    let mut frame = 1u64;
    let waker = Waker::noop();
    let vis_dir = std::env::var("NV_WRITE_W12E2_VIS").ok().filter(|v| v == "1").map(|_| {
        let dir = std::path::PathBuf::from("/tmp/w12e2_vis");
        let _ = std::fs::create_dir_all(&dir);
        dir
    });
    let capture = |name: &str, skia: &mut SkiaBackend, pixels: &mut PixelBuffer| {
        skia.rasterize(pixels, ColorRgba::rgb(246, 247, 250));
        if let Some(dir) = &vis_dir {
            let png = nativeview_test_support::golden::encode_rgba_png(
                pixels.width(),
                pixels.height(),
                &pixels.to_rgba8(),
            );
            let _ = std::fs::write(dir.join(format!("{name}.png")), png);
        }
    };

    surface.commit_to(FrameId(frame), &mut skia).unwrap();
    capture("01_closed", &mut skia, &mut pixels);

    let traits = traits_slot.borrow().clone().unwrap();
    let tip_open = open_slot.get().unwrap();
    let pop_open = pop_open_slot.get().unwrap();
    surface.run_in_runtime(|| {
        tip_open.set(true);
        pop_open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();

    // Advance ~80ms in real 16ms frames: compact Tooltip (~142ms) must be visibly further along
    // than large Popover (~236ms)!
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(16));
        surface.poll_work(waker);
        frame += 1;
        surface.commit_to(FrameId(frame), &mut skia).unwrap();
    }
    capture("02_mid_enter_tooltip_ahead_of_popover", &mut skia, &mut pixels);

    let tip_node = surface.store().find_by_test_id("vis-tip-bubble").unwrap();
    let pop_node = surface.store().find_by_test_id("vis-pop-content").unwrap();
    let tip_op_mid = surface.store().try_row::<Visual>(tip_node).unwrap().opacity();
    let pop_op_mid = surface.store().try_row::<Visual>(pop_node).unwrap().opacity();
    assert!(
        tip_op_mid > pop_op_mid,
        "compact tooltip must enter faster than large popover under AdaptiveDurationSpec::OVERLAY: tip={tip_op_mid} pop={pop_op_mid}"
    );
    // Verify rendered rects stay cleanly inside the 760x440 viewport (zero clipping).
    for (label, node) in [("tooltip", tip_node), ("popover", pop_node)] {
        let r = skia.layout_of(node).expect("overlay layout rect");
        assert!(
            r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= 760.5 && r.y + r.height <= 440.5,
            "{label} clipped outside viewport: {r:?}"
        );
    }

    // Mid-flight reversal of large Popover: must preserve C0 opacity continuity without jumping!
    surface.run_in_runtime(|| pop_open.set(false));
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();
    let pop_op_rev = surface.store().try_row::<Visual>(pop_node).unwrap().opacity();
    assert!(
        (pop_op_rev - pop_op_mid).abs() < 0.05,
        "mid-flight reversal must be C0-continuous: before={pop_op_mid} after={pop_op_rev}"
    );
    capture("03_popover_mid_flight_reversal", &mut skia, &mut pixels);

    // Let tooltip finish settling and popover finish exiting.
    for _ in 0..22 {
        std::thread::sleep(Duration::from_millis(16));
        surface.poll_work(waker);
        frame += 1;
        surface.commit_to(FrameId(frame), &mut skia).unwrap();
    }
    assert!(surface.store().find_by_test_id("vis-pop-content").is_none());
    assert_eq!(surface.store().try_row::<Visual>(tip_node).unwrap().opacity(), 1.0);
    capture("04_tooltip_settled_popover_closed", &mut skia, &mut pixels);

    // ReducedMotion(true): opening Popover snaps instantaneously to opacity 1.0 on frame 1!
    surface.run_in_runtime(|| {
        traits.set::<ReducedMotion>(true);
        pop_open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();
    let pop_rm = surface.store().find_by_test_id("vis-pop-content").unwrap();
    let vis_rm = surface.store().try_row::<Visual>(pop_rm).unwrap();
    let tr_rm = surface.store().try_row::<Transform>(pop_rm).unwrap();
    assert_eq!((vis_rm.opacity(), tr_rm.scale_x(), tr_rm.translate_y()), (1.0, 1.0, 0.0));
    capture("05_reduced_motion_instant_open", &mut skia, &mut pixels);
}
