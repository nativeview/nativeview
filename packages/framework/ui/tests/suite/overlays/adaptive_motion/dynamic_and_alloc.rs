//! Dynamic `DropdownMenu` `size_hint` cold-open scaling and `CountingAlloc == 0` steady-state
//! regression tests for Wave 12E-2.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
#[cfg(not(target_arch = "wasm32"))]
use std::rc::Rc;

#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::{FrameId, SurfaceId};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_backend_headless::HeadlessBackend;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_interop::traits::{HostToolkit, ReducedMotion, TraitOverrides};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{ChangeSet, NodeStore};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_tables::TestIdExt;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_tables::tables::Visual;
use nativeview_test_support::measure_allocs;
use nativeview_ui::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_view::{ReactiveSurface, TraitScope, view};

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dropdown_menu_dynamic_size_hint_scales_cold_open_duration_with_async_item_count() {
    use std::sync::{Arc, Condvar, Mutex};
    use std::task::{Wake, Waker};
    use std::time::{Duration, Instant};

    struct TestWake(Mutex<bool>, Condvar);
    impl Wake for TestWake {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            *self.0.lock().unwrap() = true;
            self.1.notify_one();
        }
    }

    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let small_items_slot: Rc<Cell<Option<LocalSignal<Vec<MenuItem>>>>> = Rc::new(Cell::new(None));
    let large_items_slot: Rc<Cell<Option<LocalSignal<Vec<MenuItem>>>>> = Rc::new(Cell::new(None));
    let (oc, sc, lc) = (
        Rc::clone(&open_slot),
        Rc::clone(&small_items_slot),
        Rc::clone(&large_items_slot),
    );

    // Wide adaptive range (30..1000ms) yields a ~3.2x enter-duration ratio between 1-item
    // (200x52 -> ~208ms) and 20-item (200x736 -> ~667ms) menus. Checking when the 1-item menu
    // first settles (`op_small >= 0.999`) is immune to single-tick timer scheduling jitter.
    let wide_spec = AdaptiveDurationSpec {
        min_ms: nativeview_abi::DurationMs(30),
        max_ms: nativeview_abi::DurationMs(1_000),
        reference_distance_dp: 10_000.0,
        reference_area_dp2: 140_000.0,
        exit_ratio: 0.78,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(wide_spec);
        let open = Signal::new(false);
        let small_items = LocalSignal::new(Vec::<MenuItem>::new());
        let large_items = LocalSignal::new(Vec::<MenuItem>::new());
        oc.set(Some(open));
        sc.set(Some(small_items));
        lc.set(Some(large_items));

        TraitScope::new(
            TraitOverrides::new()
                .with::<HostToolkit>(HostToolkit::Skia)
                .with::<ReducedMotion>(false),
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    DropdownMenu(
                        open: open,
                        trigger_label: "Small",
                        items: move || small_items.get(),
                        test_id: "dyn-dd-small",
                    )
                    DropdownMenu(
                        open: open,
                        trigger_label: "Large",
                        items: move || large_items.get(),
                        test_id: "dyn-dd-large",
                    )
                }
            },
        )
    });

    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    // Populate both menus asynchronously BEFORE cold open (no `overlay_size` prop, no pre-layout rect!).
    let open = open_slot.get().unwrap();
    let small_items = small_items_slot.get().unwrap();
    let large_items = large_items_slot.get().unwrap();
    surface.run_in_runtime(|| {
        small_items.set(vec![MenuItem::new("only", "Only")]);
        large_items.set(
            (0..20)
                .map(|i| MenuItem::new(format!("i{i}"), format!("Item {i}")))
                .collect(),
        );
        open.set(true);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let wake = Arc::new(TestWake(Mutex::new(false), Condvar::new()));
    let waker = Waker::from(Arc::clone(&wake));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut verified_on_small_settle = false;
    while Instant::now() < deadline {
        let _ = surface.poll_work(&waker);
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        let small_n = surface.store().find_by_test_id("dyn-dd-small-menu").unwrap();
        let large_n = surface.store().find_by_test_id("dyn-dd-large-menu").unwrap();
        let op_small = surface.store().try_row::<Visual>(small_n).unwrap().opacity();
        let op_large = surface.store().try_row::<Visual>(large_n).unwrap().opacity();
        if op_small >= 0.999 {
            assert!(
                op_large > 0.05 && op_large < 0.92,
                "when 1-item DropdownMenu settles (op_small={op_small}), 20-item menu must still be mid-flight via dynamic size_hint (op_large={op_large})"
            );
            verified_on_small_settle = true;
            break;
        }
        let mut g = wake.0.lock().unwrap();
        while !*g && Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let (ng, _) = wake.1.wait_timeout(g, rem).unwrap();
            g = ng;
        }
        *g = false;
    }
    assert!(
        verified_on_small_settle,
        "expected 1-item DropdownMenu to settle while 20-item DropdownMenu is still entering"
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
