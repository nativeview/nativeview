//! Pass 2 edge-case regressions for `overlay_motion`:
//! - `P1-1`: morph distance strictly scoped to active morph enters; never leaks into in-place
//!   reversals, sub-1px snaps, or `resolved_exit_ms`.
//! - `P1-2`: `FlushMode::Auto` re-entrant settle -> reopen and settle -> cancel -> reopen without
//!   deadlock or handle loss.
//! - `P2-1`: whitespace-only `visit_surface` / `test_id` rejection.
//! - `P2-2`: `resolved_durations()` freshness while settled (`set_reduced_motion(true -> false)`,
//!   `initially_open = true`, reactive `motion_config` switches).
//! - `P3-2`: `resolve_cached_geometry` preserves genuine zero-gap live/measured geometry.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use nativeview_interop::traits::{
    HostToolkit, ReactiveTraitStore, ReducedMotion, TraitOverrides, TraitStore,
};
use nativeview_reactive::{CopyProp, FlushMode, LocalSignal, ReactiveRuntime, Signal, create_effect};
use nativeview_view::{LazyChildren, Node, ReactiveSurface, TraitProvider, TraitScope};

use super::adaptive::resolve_cached_geometry;
use super::{
    AdaptiveDurationSpec, MemoryVisitStore, OverlayGeometry, OverlayMotionConfig,
    OverlayMotionHandle, OverlayMotionOptions, OverlayMotionPhase, OverlayMotionState,
    VisitCounterStore, VisitDecayContext, VisitDecayPolicy, provide_overlay_motion_adaptive,
    provide_visit_decay, resolve_overlay_durations, resolve_visit_surface, use_overlay_motion_with,
};
use crate::positioning::Placement;

struct WakeSignal {
    notified: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            notified: Mutex::new(false),
            cv: Condvar::new(),
        })
    }

    fn wait_until(&self, deadline: Instant) {
        let mut guard = self.notified.lock().unwrap();
        while !*guard {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let (g, _) = self.cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
        *guard = false;
    }
}

impl Wake for WakeSignal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut guard = self.notified.lock().unwrap();
        *guard = true;
        self.cv.notify_one();
    }
}

#[test]
fn morph_delta_never_leaks_into_in_place_reversals_sub_px_snaps_or_resolved_exit_ms() {
    let tip = OverlayGeometry::from_size(80.0, 28.0);
    let (in_place_enter, in_place_exit) = resolve_overlay_durations(
        &OverlayMotionConfig::ADAPTIVE_TOOLTIP,
        tip,
        None,
        None,
        false,
    );
    let (morph_enter, _) = resolve_overlay_durations(
        &OverlayMotionConfig::ADAPTIVE_TOOLTIP,
        tip,
        Some((-220.0, 0.0)),
        None,
        false,
    );
    assert!(
        morph_enter > in_place_enter + 40.0,
        "220dp morph enter ({morph_enter}) must exceed in-place enter ({in_place_enter})"
    );

    // (d) Active morph enter inflates resolved_enter_ms while keeping resolved_exit_ms in-place!
    let mut active_morph = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_TOOLTIP);
    assert!(active_morph.set_open_with_timing(
        true,
        true,
        Some((-220.0, 0.0)),
        tip,
        None,
        None,
        true,
        100.0,
    ));
    assert_eq!(active_morph.resolved_durations(), (morph_enter, in_place_exit));
    assert!((active_morph.duration_ms() - morph_enter).abs() < 1e-3);
    // Same-direction in-flight call during active morph preserves morph enter & in-place exit:
    assert!(active_morph.set_open_with_timing(
        true,
        true,
        None,
        tip,
        None,
        None,
        true,
        120.0,
    ));
    assert_eq!(active_morph.resolved_durations(), (morph_enter, in_place_exit));

    // (a) Warm-group `Exiting -> Entering` reversal skips morphing (`morph_active == false`) and
    // must NOT inflate reversal `duration_ms` or `resolved_enter_ms` with unused `morph_delta`!
    let mut rev = OverlayMotionState::new(true, OverlayMotionConfig::ADAPTIVE_TOOLTIP);
    assert!(rev.set_open_with_timing(false, false, None, tip, None, None, true, 100.0));
    assert!(rev.step(40.0));
    assert_eq!(rev.phase(), OverlayMotionPhase::Exiting);

    // Re-enter after burst window so burst_count == 0 -> duration_ms == in_place_enter exactly!
    assert!(rev.set_open_with_timing(
        true,
        true,
        Some((-220.0, 0.0)),
        tip,
        None,
        None,
        true,
        800.0,
    ));
    assert_eq!(rev.phase(), OverlayMotionPhase::Entering);
    assert_eq!(rev.resolved_durations(), (in_place_enter, in_place_exit));
    assert!(
        (rev.duration_ms() - in_place_enter).abs() < 1e-3,
        "in-place Exiting->Entering reversal must use in_place_enter ({in_place_enter}), got {}",
        rev.duration_ms()
    );

    // (b) Same-direction in-flight call while in that non-morphing `Entering` phase must NOT leak
    // `morph_delta` into `resolved_enter_ms` or `resolved_exit_ms`!
    assert!(rev.set_open_with_timing(
        true,
        true,
        Some((-220.0, 0.0)),
        tip,
        None,
        None,
        true,
        820.0,
    ));
    assert_eq!(rev.resolved_durations(), (in_place_enter, in_place_exit));

    // (c) Sub-1px `morph_delta` (`(0.5, 0.0)`) snaps without inflating `resolved_durations()`!
    let mut sub_px = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_TOOLTIP);
    assert!(!sub_px.set_open_with_timing(
        true,
        true,
        Some((0.5, 0.0)),
        tip,
        None,
        None,
        true,
        100.0,
    ));
    assert_eq!(sub_px.phase(), OverlayMotionPhase::Open);
    assert_eq!(sub_px.duration_ms(), 0.0);
    assert_eq!(sub_px.resolved_durations(), (in_place_enter, in_place_exit));
}

#[test]
fn resolved_durations_stays_fresh_when_settled_across_reduced_motion_config_and_initial_open() {
    // 1. Standalone `set_reduced_motion(true -> false)` restores baseline durations immediately!
    let mut fixed = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD.without_adaptive());
    fixed.set_reduced_motion(true);
    assert_eq!(fixed.resolved_durations(), (0.0, 0.0));
    fixed.set_reduced_motion(false);
    assert_eq!(
        fixed.resolved_durations(),
        (
            OverlayMotionConfig::STANDARD.enter_ms,
            OverlayMotionConfig::STANDARD.exit_ms
        )
    );

    let mut adaptive = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_STANDARD);
    let large = OverlayGeometry::from_size(460.0, 340.0);
    let expected_large =
        resolve_overlay_durations(&OverlayMotionConfig::ADAPTIVE_STANDARD, large, None, None, false);
    assert!(!adaptive.set_open_with_timing(false, false, None, large, None, None, false, 10.0));
    assert_eq!(adaptive.resolved_durations(), expected_large);
    adaptive.set_reduced_motion(true);
    assert_eq!(adaptive.resolved_durations(), (0.0, 0.0));
    adaptive.set_reduced_motion(false);
    assert_eq!(adaptive.resolved_durations(), expected_large);

    // 2. Reactive `use_overlay_motion_with`: `initially_open = true`, settled `ReducedMotion`
    //    `true -> false`, and settled reactive `motion_config` switches all refresh immediately!
    let handle_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let cfg_slot: Rc<Cell<Option<LocalSignal<OverlayMotionConfig>>>> = Rc::new(Cell::new(None));
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let (hc, cc, trc) = (
        Rc::clone(&handle_slot),
        Rc::clone(&cfg_slot),
        Rc::clone(&traits_slot),
    );

    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Headless);
        traits.set::<ReducedMotion>(false);
        *trc.borrow_mut() = Some(traits.clone());

        let open = Signal::new(true);
        let cfg = LocalSignal::new(OverlayMotionConfig::STANDARD);
        cc.set(Some(cfg));
        TraitProvider::new(
            traits,
            LazyChildren::new(move || {
                let h = use_overlay_motion_with(
                    CopyProp::from_derived(move || open.get()),
                    OverlayMotionOptions::reactive(CopyProp::from_derived(move || cfg.get()))
                        .size_hint(move || Some(large)),
                );
                hc.set(Some(h));
                Node::new()
            }),
        )
    });
    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(nativeview_abi::FrameId(1), &mut headless).unwrap();

    let handle = handle_slot.get().unwrap();
    let cfg = cfg_slot.get().unwrap();
    let traits = traits_slot.borrow().clone().unwrap();

    // `initially_open = true` already resolved ambient adaptive durations for 460x340!
    assert_eq!(surface.run_in_runtime(|| handle.phase()), OverlayMotionPhase::Open);
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), expected_large);

    // Settled `ReducedMotion(true -> false)` refreshes cleanly:
    surface.run_in_runtime(|| traits.set::<ReducedMotion>(true));
    surface.commit_to(nativeview_abi::FrameId(2), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), (0.0, 0.0));

    surface.run_in_runtime(|| traits.set::<ReducedMotion>(false));
    surface.commit_to(nativeview_abi::FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), expected_large);

    // Settled reactive `motion_config` switch to `Fixed` refreshes immediately while settled `Open`:
    surface.run_in_runtime(|| {
        cfg.set(
            OverlayMotionConfig {
                enter_ms: 210.0,
                exit_ms: 95.0,
                ..OverlayMotionConfig::STANDARD
            }
            .without_adaptive(),
        );
    });
    surface.commit_to(nativeview_abi::FrameId(4), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), (210.0, 95.0));
}

#[test]
fn flush_mode_auto_settle_reopen_and_cancel_reopen_never_deadlock_or_drop_task_handle() {
    use nativeview_reactive::{create_child_scope, current_scope_id, dispose_scope, in_scope};

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let _guard = rt.enter();
    let wake_sig = WakeSignal::new();
    let waker = Waker::from(Arc::clone(&wake_sig));

    let reopen_count = Rc::new(Cell::new(0u32));
    let cancel_rearm_count = Rc::new(Cell::new(0u32));

    let scope = create_child_scope(current_scope_id()).expect("child scope");
    let (rc, crc) = (Rc::clone(&reopen_count), Rc::clone(&cancel_rearm_count));
    let (open, handle) = in_scope(scope, move || {
        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
        nativeview_interop::traits::provide_root_trait_store(traits.clone());

        let open = Signal::new(false);
        let fast_cfg = OverlayMotionConfig {
            // `enter_ms = 140.0` guarantees tick 1 (`dt.clamp(1.0, 100.0) <= 100.0`) always lands
            // mid-flight in `Entering` (`0 < opacity < 1`), exercising both settle->reopen and
            // mid-flight cancel->respawn deterministically under any CPU load.
            enter_ms: 140.0,
            exit_ms: 20.0,
            ..OverlayMotionConfig::STANDARD
        }
        .without_adaptive();
        let handle = use_overlay_motion_with(
            CopyProp::from_derived(move || open.get()),
            OverlayMotionOptions::new(fast_cfg),
        );

        // Scenario A: FlushMode::Auto observer on `is_mounted()` synchronously reopens on the
        // first settle to `Closed`!
        let saw_mounted = Cell::new(false);
        let rc_a = Rc::clone(&rc);
        create_effect(move || {
            let m = handle.is_mounted();
            if m {
                saw_mounted.set(true);
            } else if saw_mounted.get() && rc_a.get() == 0 {
                rc_a.set(1);
                open.set(true);
            }
        });

        // Scenario B: On the first mid-flight `Entering` tick of the reopened overlay (`rc == 1`,
        // `0 < opacity < 1`), synchronously cancel via `ReducedMotion(true)` then re-arm
        // `ReducedMotion(false)` + `open.set(false)` to spawn a newer task generation while the
        // older task is still unwinding its tick!
        create_effect(move || {
            let f = handle.frame(Placement::BottomStart, false);
            if f.phase == OverlayMotionPhase::Entering
                && f.opacity > 0.0
                && rc.get() == 1
                && crc.get() == 0
            {
                crc.set(1);
                traits.set::<ReducedMotion>(true);
                traits.set::<ReducedMotion>(false);
                open.set(false);
            }
        });
        (open, handle)
    });

    let pump_until = |label: &str, pred: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !pred() {
            let _ = rt.poll_work(&waker);
            if pred() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            wake_sig.wait_until(deadline);
        }
    };

    // 1. Open -> settles to `Open`.
    open.set(true);
    pump_until("initial open settle", &|| {
        handle.phase() == OverlayMotionPhase::Open
    });

    // 2. Close -> settles to `Closed` -> Scenario A observer synchronously reopens (`open=true`)
    //    -> settles back to `Open` -> Scenario B observer synchronously cancels & starts close
    //    -> settles cleanly to `Closed` with zero deadlock or orphaned timers!
    open.set(false);
    pump_until("re-entrant reopen + cancel-rearm close settle", &|| {
        reopen_count.get() == 1
            && cancel_rearm_count.get() == 1
            && handle.phase() == OverlayMotionPhase::Closed
            && !handle.is_mounted()
    });

    assert_eq!(reopen_count.get(), 1);
    assert_eq!(cancel_rearm_count.get(), 1);
    assert_eq!(handle.frame(Placement::BottomStart, false).opacity, 0.0);
    // Final sanity: a subsequent open still animates cleanly to Open (proving anim_task was cleared!).
    open.set(true);
    pump_until("post-reentry open settle", &|| {
        handle.phase() == OverlayMotionPhase::Open && handle.is_mounted()
    });
    assert_eq!(handle.frame(Placement::BottomStart, false).opacity, 1.0);
    dispose_scope(scope);
}

#[test]
fn whitespace_visit_surface_never_pollutes_and_live_zero_gap_never_borrows_hint_travel() {
    // P2-1: whitespace-only `visit_surface` / `test_id` must resolve to `None`.
    assert_eq!(
        resolve_visit_surface(Some("   ".into()), Some("valid-tid".into())),
        None
    );
    assert_eq!(
        resolve_visit_surface(None, Some(" \t\n ".into())),
        None
    );
    assert_eq!(
        resolve_visit_surface(Some(" surface ".into()), None).as_deref(),
        Some(" surface ")
    );

    #[derive(Clone, Default)]
    struct TrackingStore {
        inner: MemoryVisitStore,
        saved: Rc<RefCell<Vec<String>>>,
    }
    impl VisitCounterStore for TrackingStore {
        fn load(&self, surface: &str) -> Option<u32> {
            self.inner.load(surface)
        }
        fn save(&self, surface: &str, count: u32) -> bool {
            self.saved.borrow_mut().push(surface.to_owned());
            self.inner.save(surface, count)
        }
    }

    let store = TrackingStore::default();
    let store_in = store.clone();
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let oc = Rc::clone(&open_slot);
    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        provide_visit_decay(VisitDecayContext::new(store_in.clone(), VisitDecayPolicy::new(1, 4)));
        let open = Signal::new(false);
        oc.set(Some(open));
        let _ = use_overlay_motion_with(
            CopyProp::from_derived(move || open.get()),
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD).visit_surface("  \t  "),
        );
        TraitScope::new(
            TraitOverrides::new().with::<HostToolkit>(HostToolkit::Headless),
            Node::new(),
        )
    });
    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(nativeview_abi::FrameId(1), &mut headless).unwrap();
    let open = open_slot.get().unwrap();
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(2), &mut headless).unwrap();
    assert!(
        store.saved.borrow().is_empty(),
        "whitespace-only visit_surface must never persist to VisitCounterStore: {:?}",
        store.saved.borrow()
    );

    // P3-2: Genuine zero-gap `live` or `measured` geometry must NOT borrow `hint.travel`!
    let live_zero_gap = OverlayGeometry::from_size(300.0, 200.0);
    let hint_with_travel = OverlayGeometry::from_size(80.0, 28.0).with_travel(0.0, 180.0);
    assert_eq!(
        resolve_cached_geometry(
            Some(live_zero_gap),
            None,
            None,
            Some(hint_with_travel),
            None,
        ),
        live_zero_gap,
        "live zero-gap measurement must never borrow hint.travel"
    );
    assert_eq!(
        resolve_cached_geometry(
            None,
            Some(live_zero_gap),
            None,
            Some(hint_with_travel),
            None,
        ),
        live_zero_gap,
        "measured zero-gap geometry must never borrow hint.travel"
    );
    // When neither live nor measured is available, cached `last` may adopt explicit hint travel.
    assert_eq!(
        resolve_cached_geometry(
            None,
            None,
            Some(live_zero_gap),
            Some(OverlayGeometry::ZERO.with_travel(0.0, 64.0)),
            None,
        ),
        OverlayGeometry::from_size(300.0, 200.0).with_travel(0.0, 64.0)
    );
}
