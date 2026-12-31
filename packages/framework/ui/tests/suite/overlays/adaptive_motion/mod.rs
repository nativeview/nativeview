//! Integration, zero-allocation, and regression tests for Wave 12E-2 — size- and
//! distance-aware adaptive durations (`AdaptiveDurationMode`) and `VisitDecayContext` wired
//! across `Popover`, `DropdownMenu`, `HoverCard`, `Tooltip`, `ContextMenu`, and `CollectionView`.

#[cfg(not(target_arch = "wasm32"))]
mod skia_and_collections;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{
    HostToolkit, ReactiveTraitStore, ReducedMotion, TraitOverrides, TraitStore,
};
use nativeview_reactive::{CopyProp, LocalSignal, Signal};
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
        assert_eq!(store.load(surface_key), Some(1));
        let node = surface.store().find_by_test_id(content_tid).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        let tr = surface.store().try_row::<Transform>(node).unwrap();
        assert!(vis.opacity() < 0.05 && tr.scale_x() < 0.99);
    }

    // Close Visit 1 cleanly via ReducedMotion snap, then open Visit 2 and Visit 3 (> drop_after_visits = 2).
    for expected_visit in [2u32, 3u32] {
        surface.run_in_runtime(|| {
            traits.set::<ReducedMotion>(true);
            pop_open.set(false);
            dd_open.set(false);
            hc_open.set(false);
            tip_open.set(false);
        });
        close_cm(&mut surface, &mut headless, &mut frame, &mut ts);
        surface.run_in_runtime(|| traits.set::<ReducedMotion>(false));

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
            assert_eq!(store.load(id), Some(expected_visit));
        }
    }

    // Visit 3 (> drop_after_visits = 2): ALL 5 overlays snap instantaneously to opacity 1.0, scale 1.0!
    for content_tid in [
        "adapt-pop-content",
        "adapt-dd-menu",
        "adapt-hc-content",
        "adapt-tip-bubble",
        "adapt-cm-menu",
    ] {
        let node = surface.store().find_by_test_id(content_tid).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        let tr = surface.store().try_row::<Transform>(node).unwrap();
        assert_eq!((vis.opacity(), tr.scale_x(), tr.translate_x(), tr.translate_y()), (1.0, 1.0, 0.0, 0.0));
    }

    // Closing past drop_after_visits unmounts ALL 5 immediately on frame 1!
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
        assert!(surface.store().find_by_test_id(content_tid).is_none());
    }
}

#[test]
fn per_overlay_motion_config_with_adaptive_and_without_adaptive_override_ambient() {
    let zero_spec = AdaptiveDurationSpec {
        min_ms: 0,
        max_ms: 0,
        ..AdaptiveDurationSpec::OVERLAY
    };
    let custom_spec = AdaptiveDurationSpec {
        min_ms: 140,
        max_ms: 340,
        ..AdaptiveDurationSpec::OVERLAY
    };
    let fixed_instant = OverlayMotionConfig {
        enter_ms: 0.0,
        exit_ms: 0.0,
        ..OverlayMotionConfig::STANDARD.without_adaptive()
    };

    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let tip_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let pop_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let fixed_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let custom_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let (oc, tc, pc, fc, cc) = (
        Rc::clone(&open_slot),
        Rc::clone(&tip_slot),
        Rc::clone(&pop_slot),
        Rc::clone(&fixed_slot),
        Rc::clone(&custom_slot),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let open = Signal::new(false);
        oc.set(Some(open));
        let open_prop = CopyProp::from_derived(move || open.get());
        tc.set(Some(use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::TOOLTIP)
                .geometry(|| Some(OverlayGeometry::from_size(80.0, 28.0))),
        )));
        pc.set(Some(use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
                .geometry(|| Some(OverlayGeometry::from_size(460.0, 360.0).with_travel(0.0, 80.0))),
        )));
        fc.set(Some(use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD.without_adaptive())
                .geometry(|| Some(OverlayGeometry::from_size(600.0, 500.0).with_travel(300.0, 0.0))),
        )));
        cc.set(Some(use_overlay_motion_with(
            open_prop,
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD.with_adaptive(custom_spec))
                .geometry(|| Some(OverlayGeometry::from_size(600.0, 500.0).with_travel(300.0, 0.0))),
        )));
        TraitScope::new(
            TraitOverrides::new()
                .with::<HostToolkit>(HostToolkit::Skia)
                .with::<ReducedMotion>(false),
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Popover(
                        open: open,
                        trigger_label: "Inherit",
                        test_id: "inherit-pop",
                    ) { Text("Inherits OVERLAY (120..300ms)") }
                    Popover(
                        open: open,
                        trigger_label: "Fixed Instant",
                        motion_config: fixed_instant,
                        test_id: "fixed-pop",
                    ) { Text("Pins Fixed 0ms despite ambient OVERLAY") }
                    Popover(
                        open: open,
                        trigger_label: "Custom Spec",
                        motion_config: OverlayMotionConfig::STANDARD.with_adaptive(zero_spec),
                        test_id: "custom-pop",
                    ) { Text("Overrides ambient OVERLAY with 0ms spec") }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let open = open_slot.get().unwrap();
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // Hook duration checks: Inherit scales by size, Fixed pins to 150/110, Spec overrides to 340.
    let (tip_enter, tip_exit) = surface.run_in_runtime(|| tip_slot.get().unwrap().resolved_durations());
    let (pop_enter, pop_exit) = surface.run_in_runtime(|| pop_slot.get().unwrap().resolved_durations());
    let fixed_durs = surface.run_in_runtime(|| fixed_slot.get().unwrap().resolved_durations());
    let (custom_enter, _) = surface.run_in_runtime(|| custom_slot.get().unwrap().resolved_durations());
    assert!(tip_enter >= 120.0 && tip_enter < pop_enter && pop_enter <= 300.0);
    assert!(tip_exit <= pop_exit && pop_exit < pop_enter);
    assert_eq!(fixed_durs, (150.0, 110.0), "without_adaptive() must ignore ambient OVERLAY");
    assert_eq!(custom_enter, 340.0, "with_adaptive() must override ambient OVERLAY");

    // Real Popover component checks under HostToolkit::Skia:
    // - inherit-pop enters animated (opacity < 0.05) via ambient OVERLAY.
    // - fixed-pop (`without_adaptive()` + 0ms) snaps to opacity 1.0 (proving Fixed overrides ambient!).
    // - custom-pop (`with_adaptive(zero_spec)`) snaps to opacity 1.0 (proving per-component prop!).
    let inherit_vis = surface
        .store()
        .try_row::<Visual>(surface.store().find_by_test_id("inherit-pop-content").unwrap())
        .unwrap();
    let fixed_vis = surface
        .store()
        .try_row::<Visual>(surface.store().find_by_test_id("fixed-pop-content").unwrap())
        .unwrap();
    let custom_vis = surface
        .store()
        .try_row::<Visual>(surface.store().find_by_test_id("custom-pop-content").unwrap())
        .unwrap();
    assert!(inherit_vis.opacity() < 0.05, "ambient Inherit popover must enter animated");
    assert_eq!(fixed_vis.opacity(), 1.0, "without_adaptive() Popover must ignore ambient OVERLAY");
    assert_eq!(custom_vis.opacity(), 1.0, "with_adaptive(zero_spec) Popover must override ambient");
}

#[test]
fn anonymous_overlays_never_pollute_visit_store_and_visit_surface_prop_overrides_test_id() {
    #[derive(Clone, Default)]
    struct TrackingStore {
        keys: Rc<RefCell<Vec<String>>>,
        inner: MemoryVisitStore,
    }
    impl VisitCounterStore for TrackingStore {
        fn load(&self, surface: &str) -> Option<u32> {
            self.inner.load(surface)
        }
        fn save(&self, surface: &str, count: u32) -> bool {
            self.keys.borrow_mut().push(surface.to_owned());
            self.inner.save(surface, count)
        }
    }

    let tracker = TrackingStore::default();
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let items_slot: Rc<Cell<Option<LocalSignal<Vec<MenuItem>>>>> = Rc::new(Cell::new(None));
    let (oc, ic) = (Rc::clone(&open_slot), Rc::clone(&items_slot));
    let tracker_in = tracker.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        provide_visit_decay(VisitDecayContext::new(tracker_in.clone(), VisitDecayPolicy::new(1, 5)));
        let open = Signal::new(false);
        let async_items = LocalSignal::new(Vec::<MenuItem>::new());
        oc.set(Some(open));
        ic.set(Some(async_items));

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                // Anonymous overlays (no test_id, no visit_surface) -> MUST record ZERO keys!
                Popover(open: open, trigger_label: "Anon Pop") { Text("Anon") }
                DropdownMenu(open: open, trigger_label: "Anon DD", items: move || async_items.get())
                HoverCard(trigger: AnyView::new(Text("Anon HC")), open: open) { Text("Anon") }
                Tooltip(content: "Anon Tip", open: open) { Text("Anon") }
                ContextMenu(items: vec![MenuItem::new("a", "A")], presentation: PresentationPolicy::CUSTOM) {
                    Text("Anon CM")
                }
                // Explicit visit_surface overrides test_id; empty visit_surface disables tracking!
                Popover(open: open, trigger_label: "Named", test_id: "pop-tid", visit_surface: "prefs.pop") {
                    Text("Named")
                }
                Tooltip(content: "Muted", open: open, test_id: "muted-tip", visit_surface: "") {
                    Text("Muted")
                }
                ContextMenu(
                    items: vec![MenuItem::new("b", "B")],
                    presentation: PresentationPolicy::CUSTOM,
                    test_id: "cm-tid",
                    visit_surface: "row.cm",
                ) {
                    Text("Named CM")
                }
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Populate DropdownMenu items asynchronously BEFORE cold open (P3-3 dynamic size_hint check)
    // and open all overlays + both ContextMenus.
    let open = open_slot.get().unwrap();
    let async_items = items_slot.get().unwrap();
    surface.run_in_runtime(|| {
        async_items.set((0..10).map(|i| MenuItem::new(format!("k{i}"), format!("Item {i}"))).collect());
        open.set(true);
    });
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // Trigger both anonymous and named ContextMenus.
    let mut cm_triggers = Vec::new();
    for node in surface.store().live_nodes() {
        if surface
            .store()
            .try_row::<nativeview_tables::tables::DebugId>(node)
            .is_some_and(|d| d.slot() == "context-menu-trigger")
        {
            cm_triggers.push(node);
        }
    }
    assert_eq!(cm_triggers.len(), 2);
    let mut ev = EventBatchBuf::new();
    for (idx, trig) in cm_triggers.into_iter().enumerate() {
        ev.push_context_menu(SurfaceId::ROOT, trig, TimestampUs(20 + idx as u64), 40.0, 40.0);
    }
    surface.dispatch_events(ev.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    let mut recorded = tracker.keys.borrow().clone();
    recorded.sort();
    assert_eq!(
        recorded,
        vec!["prefs.pop".to_owned(), "row.cm".to_owned()],
        "only explicit non-empty visit_surface keys must be recorded (zero ephemeral nv-* pollution!)"
    );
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
