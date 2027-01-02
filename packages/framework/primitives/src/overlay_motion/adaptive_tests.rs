use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_interop::traits::{
    HostToolkit, ReactiveTraitStore, ReducedMotion, TraitOverrides, TraitStore,
};
use nativeview_reactive::{CopyProp, FlushMode, ReactiveRuntime, Signal};
use nativeview_view::{LazyChildren, Node, ReactiveSurface, TraitProvider, TraitScope};

use super::*;
use crate::positioning::{Placement, Rect};

#[test]
fn adaptive_duration_scales_monotonically_from_tooltip_to_menu_to_popover() {
    let spec = AdaptiveDurationSpec::OVERLAY;
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let small =
        resolve_overlay_durations(&cfg, OverlayGeometry::from_size(80.0, 28.0), None, None, false);
    let medium = resolve_overlay_durations(
        &cfg,
        OverlayGeometry::from_size(220.0, 220.0),
        None,
        None,
        false,
    );
    let large = resolve_overlay_durations(
        &cfg,
        OverlayGeometry::from_size(480.0, 360.0),
        None,
        None,
        false,
    );

    assert!(small.0 >= spec.min_ms.0 as f32 && small.0 < medium.0);
    assert!(medium.0 < large.0 && large.0 <= spec.max_ms.0 as f32);
    assert!(small.1 >= spec.min_ms.0 as f32 && small.1 <= medium.1 && medium.1 < large.1);
    assert!(large.1 <= large.0 && large.1 <= spec.max_ms.0 as f32);
}

#[test]
fn warm_group_morph_scales_with_morph_delta_and_stale_delta_never_inflates_exit() {
    let cfg = OverlayMotionConfig::ADAPTIVE_TOOLTIP;
    let geom = OverlayGeometry::from_size(88.0, 28.0);

    let mut near = OverlayMotionState::new(false, cfg);
    assert!(near.set_open_with_timing(
        true,
        true,
        Some((-14.0, 0.0)),
        geom,
        None,
        None,
        true,
        1_000.0,
    ));
    let mut far = OverlayMotionState::new(false, cfg);
    assert!(far.set_open_with_timing(
        true,
        true,
        Some((-220.0, 0.0)),
        geom,
        None,
        None,
        true,
        1_000.0,
    ));
    assert!(
        far.duration_ms() > near.duration_ms() + 30.0,
        "longer morph travel must take longer: near={} far={}",
        near.duration_ms(),
        far.duration_ms()
    );
    assert!(far.duration_ms() <= AdaptiveDurationSpec::OVERLAY.max_ms.0 as f32);
    assert_eq!(far.frame(Placement::Top, false).opacity, 1.0);
    assert!((far.frame(Placement::Top, false).translate_x + 220.0).abs() < 1e-3);

    // P1-4: Non-instant cold open ignores stale morph_delta, AND closing after a 220dp morph
    // must use Tooltip B's normal in-place exit duration (~120 ms), NOT the 220 dp travel!
    let mut cold = OverlayMotionState::new(false, cfg);
    assert!(cold.set_open_with_timing(
        true,
        false,
        Some((-220.0, 0.0)),
        geom,
        None,
        None,
        true,
        1_000.0,
    ));
    assert!(
        cold.duration_ms() < far.duration_ms() - 40.0,
        "cold non-instant open must ignore stale morph_delta: cold={} far={}",
        cold.duration_ms(),
        far.duration_ms()
    );
    while far.step(16.0) {}
    assert_eq!(far.phase(), OverlayMotionPhase::Open);
    assert!(far.set_open_with_timing(
        false,
        false,
        Some((-220.0, 0.0)),
        geom,
        None,
        None,
        true,
        2_000.0,
    ));
    let expected_in_place = resolve_overlay_durations(&cfg, geom, None, None, false);
    assert_eq!(
        far.duration_ms(),
        expected_in_place.1,
        "tooltip exit must ignore stale morph_delta and use in-place exit duration"
    );
}

#[test]
fn visit_decay_tightens_monotonically_and_drop_cutoff_snaps_without_min_ms_revival() {
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let geom = OverlayGeometry::from_size(420.0, 300.0).with_travel(0.0, 120.0);
    let policy = VisitDecayPolicy::new(1, 4);

    let mut prev_enter = f32::INFINITY;
    let mut prev_exit = f32::INFINITY;
    for visit_n in 1..=4 {
        let visit = policy.resolve(visit_n, MotionPreference::Full);
        let (enter, exit) = resolve_overlay_durations(&cfg, geom, None, Some(visit), false);
        assert!(enter > 0.0 && exit > 0.0);
        if visit_n > 1 {
            assert!(enter < prev_enter, "visit {visit_n}: {enter} !< {prev_enter}");
            assert!(exit < prev_exit, "visit {visit_n}: {exit} !< {prev_exit}");
        }
        prev_enter = enter;
        prev_exit = exit;
    }

    let dropped = policy.resolve(5, MotionPreference::Full);
    assert_eq!(
        resolve_overlay_durations(&cfg, geom, None, Some(dropped), false),
        (0.0, 0.0)
    );

    let mut st = OverlayMotionState::new(false, cfg);
    assert!(!st.set_open_with_timing(true, false, None, geom, Some(dropped), None, true, 500.0));
    assert_eq!((st.phase(), st.progress(), st.duration_ms()), (OverlayMotionPhase::Open, 1.0, 0.0));

    // Fixed config with VisitDecay also scales and snaps cleanly.
    let fixed = OverlayMotionConfig::STANDARD.without_adaptive();
    let v1 = resolve_overlay_durations(&fixed, geom, None, Some(policy.resolve(1, MotionPreference::Full)), false);
    let v3 = resolve_overlay_durations(&fixed, geom, None, Some(policy.resolve(3, MotionPreference::Full)), false);
    let v5 = resolve_overlay_durations(&fixed, geom, None, Some(dropped), false);
    assert_eq!(v1, (150.0, 110.0));
    assert!(v3.0 < v1.0 && v3.1 < v1.1);
    assert_eq!(v5, (0.0, 0.0));

    // P3-3: Zero-step morph-exit reversal snaps cleanly when VisitDecay drops resume_ms to 0.
    let mut rm = OverlayMotionState::new(false, OverlayMotionConfig::TOOLTIP);
    assert!(rm.set_open_with_timing(true, true, Some((-80.0, 0.0)), geom, None, None, true, 100.0));
    assert!(rm.step(30.0));
    assert!(rm.set_open_with_timing(false, false, None, geom, None, None, true, 400.0));
    assert!(!rm.set_open_with_timing(true, false, None, geom, Some(dropped), None, true, 700.0));
    assert_eq!((rm.phase(), rm.progress(), rm.duration_ms()), (OverlayMotionPhase::Open, 1.0, 0.0));
}

#[test]
fn reduced_motion_mid_flight_clears_resolved_and_active_durations_and_snaps() {
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let geom = OverlayGeometry::from_size(480.0, 360.0).with_travel(200.0, 150.0);

    // P2-1: Mid-flight set_reduced_motion(true) must zero duration_ms() AND resolved_durations().
    let mut st = OverlayMotionState::new(false, cfg);
    assert!(st.set_open_with_timing(true, false, None, geom, None, None, true, 100.0));
    assert!(st.duration_ms() > 200.0 && st.resolved_durations().0 > 200.0);
    assert!(st.step(40.0));
    st.set_reduced_motion(true);
    assert_eq!(st.phase(), OverlayMotionPhase::Open);
    assert_eq!(st.progress(), 1.0);
    assert_eq!(st.duration_ms(), 0.0);
    assert_eq!(st.resolved_durations(), (0.0, 0.0));
    let f = st.frame(Placement::BottomStart, false);
    assert_eq!((f.opacity, f.scale, f.translate_x, f.translate_y), (1.0, 1.0, 0.0, 0.0));

    // P3-3: Headless (!animate) snap also sets duration_ms() == 0.0 while keeping resolved_durations().
    let mut headless = OverlayMotionState::new(false, cfg);
    assert_eq!(headless.duration_ms(), 0.0);
    assert!(!headless.set_open_with_timing(true, false, None, geom, None, None, false, 100.0));
    assert_eq!(headless.duration_ms(), 0.0);
    assert!(headless.resolved_durations().0 > 200.0);
}

#[test]
fn adaptive_mid_flight_reversal_and_same_direction_in_flight_calls_preserve_continuity() {
    let mut cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    cfg.rapid_window_ms = 260.0;
    let geom = OverlayGeometry::from_size(440.0, 320.0).with_travel(0.0, 60.0);
    let mut st = OverlayMotionState::new(false, cfg);

    assert!(st.set_open_with_timing(true, false, None, geom, None, None, true, 1_000.0));
    let enter_dur = st.duration_ms();
    assert!(enter_dur > 200.0);
    assert!(st.step(enter_dur * 0.45));
    let before_same = st.frame(Placement::BottomStart, false);

    // P1-3: Same-direction in-flight calls (e.g. reactive config updates) must NOT increment
    // burst_count, restart progress, or snap!
    for i in 1..=6u32 {
        assert!(st.set_open_with_timing(
            true,
            false,
            None,
            geom,
            None,
            None,
            true,
            1_000.0 + f64::from(i) * 10.0,
        ));
        assert_eq!(st.burst_count(), 0, "same-direction call must not increment burst_count");
        assert_eq!(st.frame(Placement::BottomStart, false), before_same);
    }

    // Same-direction during active morph must also preserve morph_active and progress!
    let mut morph = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_TOOLTIP);
    assert!(morph.set_open_with_timing(
        true,
        true,
        Some((-120.0, 0.0)),
        OverlayGeometry::from_size(80.0, 28.0),
        None,
        None,
        true,
        1_000.0,
    ));
    assert!(morph.step(40.0));
    let mid_morph = morph.frame(Placement::Top, false);
    assert!(mid_morph.translate_x < -10.0);
    assert!(morph.set_open_with_timing(
        true,
        true,
        Some((-120.0, 0.0)),
        OverlayGeometry::from_size(80.0, 28.0),
        None,
        None,
        true,
        1_050.0,
    ));
    assert_eq!(morph.burst_count(), 0);
    assert_eq!(morph.frame(Placement::Top, false), mid_morph);

    // Reverse Entering -> Exiting with ZERO geometry passed -> reuses cached last non-zero size
    // and preserves exact C0 continuity!
    assert!(st.set_open_with_timing(
        false,
        false,
        None,
        OverlayGeometry::ZERO,
        None,
        None,
        true,
        1_500.0,
    ));
    let after_exit = st.frame(Placement::BottomStart, false);
    assert!((after_exit.opacity - before_same.opacity).abs() < 1e-4);
    assert!((after_exit.scale - before_same.scale).abs() < 1e-4);
    assert!((after_exit.translate_y - before_same.translate_y).abs() < 1e-3);
    let exit_dur = st.duration_ms();
    assert!(exit_dur > AdaptiveDurationSpec::OVERLAY.min_ms.0 as f32 + 30.0);

    // Reverse Exiting -> Entering mid-flight -> C0-continuous again.
    assert!(st.step(exit_dur * 0.3));
    let before_reopen = st.frame(Placement::BottomStart, false);
    assert!(before_reopen.opacity < after_exit.opacity);
    assert!(st.set_open_with_timing(
        true,
        false,
        None,
        OverlayGeometry::ZERO,
        None,
        None,
        true,
        1_900.0,
    ));
    let after_reopen = st.frame(Placement::BottomStart, false);
    assert!((after_reopen.opacity - before_reopen.opacity).abs() < 1e-4);
    assert!((after_reopen.scale - before_reopen.scale).abs() < 1e-4);
    assert!((after_reopen.translate_y - before_reopen.translate_y).abs() < 1e-3);
}

#[test]
fn from_rects_uses_edge_to_edge_gap_without_double_counting_size_and_handles_non_finite() {
    // P2-3: 80x28 tooltip 6px below a wide 400x36 button -> exact (0, 6) edge gap, NOT ~160px center delta!
    let tip = OverlayGeometry::from_rects(
        Rect::new(0.0, 0.0, 400.0, 36.0),
        Rect::new(0.0, 42.0, 80.0, 28.0),
    );
    assert_eq!((tip.width, tip.height, tip.travel), (80.0, 28.0, (0.0, 6.0)));

    // 400x300 popover 4px below a 100x36 button -> exact (0, 4) gap (zero size double-counting).
    let pop = OverlayGeometry::from_rects(
        Rect::new(0.0, 0.0, 100.0, 36.0),
        Rect::new(0.0, 40.0, 400.0, 300.0),
    );
    assert_eq!((pop.width, pop.height, pop.travel), (400.0, 300.0, (0.0, 4.0)));

    // Pointer (120, 80, 0, 0) touching a 200x160 context menu -> exact (0, 0) gap.
    let cm = OverlayGeometry::from_rects(
        Rect::new(120.0, 80.0, 0.0, 0.0),
        Rect::new(120.0, 80.0, 200.0, 160.0),
    );
    assert_eq!((cm.width, cm.height, cm.travel), (200.0, 160.0, (0.0, 0.0)));

    // Detached overlay -> exact signed edge separation.
    let far = OverlayGeometry::from_rects(
        Rect::new(0.0, 0.0, 40.0, 40.0),
        Rect::new(240.0, 160.0, 200.0, 120.0),
    );
    assert_eq!(far.travel, (200.0, 120.0));
    let above = OverlayGeometry::from_rects(
        Rect::new(0.0, 100.0, 80.0, 32.0),
        Rect::new(0.0, 62.0, 80.0, 32.0),
    );
    assert_eq!(above.travel, (0.0, -6.0));

    // Non-finite sanitization.
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let spec = AdaptiveDurationSpec::OVERLAY;
    for bad in [
        OverlayGeometry::new(f32::NAN, f32::NAN, (f32::NAN, f32::INFINITY)),
        OverlayGeometry::new(-50.0, -20.0, (f32::NEG_INFINITY, f32::NAN)),
        OverlayGeometry::new(f32::INFINITY, 200.0, (0.0, 0.0)),
        OverlayGeometry::ZERO,
    ] {
        let (en, ex) = resolve_overlay_durations(&cfg, bad, Some((f32::NAN, f32::INFINITY)), None, false);
        assert!(en.is_finite() && ex.is_finite());
        assert!((spec.min_ms.0 as f32..=spec.max_ms.0 as f32).contains(&en));
        assert!((spec.min_ms.0 as f32..=en).contains(&ex));
    }
    let safe = OverlayGeometry::from_rects(
        Rect::new(f32::NAN, 10.0, -5.0, 20.0),
        Rect::new(100.0, 50.0, 240.0, 120.0),
    );
    assert_eq!((safe.width, safe.height, safe.travel.0), (240.0, 120.0, 0.0));
    assert!(safe.travel.1.is_finite());
}

#[test]
fn adaptive_mode_fixed_overrides_ambient_and_hook_preserves_measured_over_hint_and_reversal_visits() {
    let custom_spec = AdaptiveDurationSpec {
        min_ms: nativeview_abi::DurationMs(140),
        max_ms: nativeview_abi::DurationMs(360),
        ..AdaptiveDurationSpec::OVERLAY
    };
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        assert_eq!(use_overlay_motion_adaptive(), None);
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        assert_eq!(use_overlay_motion_adaptive(), Some(AdaptiveDurationSpec::OVERLAY));

        let large = OverlayGeometry::from_size(600.0, 500.0).with_travel(300.0, 300.0);

        // P1-1: `.without_adaptive()` (`AdaptiveDurationMode::Fixed`) overrides ambient context!
        let mut pinned = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD.without_adaptive());
        assert!(pinned.set_open_with_timing(
            true,
            false,
            None,
            large,
            None,
            use_overlay_motion_adaptive(),
            true,
            100.0,
        ));
        assert_eq!(pinned.duration_ms(), 150.0);
        assert_eq!(pinned.resolved_durations(), (150.0, 110.0));

        // `.with_adaptive(custom_spec)` (`AdaptiveDurationMode::Spec`) also overrides ambient!
        let mut custom = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD.with_adaptive(custom_spec));
        assert!(custom.set_open_with_timing(
            true,
            false,
            None,
            large,
            None,
            use_overlay_motion_adaptive(),
            true,
            100.0,
        ));
        assert_eq!(custom.duration_ms(), 360.0);

        provide_overlay_motion_fixed();
        assert_eq!(use_overlay_motion_adaptive(), None);
    });

    // P1-2 (reversal must NOT double-count visits or snap across drop_after_visits=1) +
    // P2-2 (real measured geometry via record_geometry must beat static size_hint on Close #1 & Open #2)!
    let store = MemoryVisitStore::default();
    let policy = VisitDecayPolicy::new(1, 1);
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let handle_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let (oc, hc, tc) = (
        Rc::clone(&open_slot),
        Rc::clone(&handle_slot),
        Rc::clone(&traits_slot),
    );
    let store_in = store.clone();
    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        provide_visit_decay(VisitDecayContext::new(store_in.clone(), policy));
        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
        *tc.borrow_mut() = Some(traits.clone());
        let open = Signal::new(false);
        oc.set(Some(open));
        let hc_inner = Rc::clone(&hc);
        TraitProvider::new(
            traits,
            Node::new().child(LazyChildren(move || {
                let handle = use_overlay_motion_with(
                    CopyProp::from_derived(move || open.get()),
                    OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
                        .size_hint(|| Some(OverlayGeometry::from_size(80.0, 28.0)))
                        .visit_surface("reversal-pop"),
                );
                hc_inner.set(Some(handle));
            })),
        )
    });
    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(nativeview_abi::FrameId(1), &mut headless).unwrap();
    let open = open_slot.get().unwrap();
    let handle = handle_slot.get().unwrap();
    let traits = traits_slot.borrow().clone().unwrap();

    // Open #1 (no real measurement yet -> uses 80x28 size_hint -> small enter ~142ms).
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(2), &mut headless).unwrap();
    assert_eq!(store.load("reversal-pop"), Some(1));
    let (hint_enter, _) = surface.run_in_runtime(|| handle.resolved_durations());
    assert!(hint_enter < 160.0, "expected hint duration < 160ms, got {hint_enter}");

    // Frame 2 layout reports real 460x340 measured geometry!
    surface.run_in_runtime(|| {
        handle.record_geometry(Some(OverlayGeometry::from_size(460.0, 340.0)));
    });

    // Close #1 -> enters Exiting using real measured 460x340 (exit > 175ms, NOT 120ms from 80x28 hint!).
    surface.run_in_runtime(|| open.set(false));
    surface.commit_to(nativeview_abi::FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| handle.phase()), OverlayMotionPhase::Exiting);
    let (_, measured_exit) = surface.run_in_runtime(|| handle.resolved_durations());
    assert!(measured_exit > 175.0, "Close #1 must use measured 460x340, got {measured_exit}");

    // P1-2: Reverse mid-exit (`open: false -> true`) while still mounted in `Exiting`!
    // Must stay on visit 1 (NOT increment to visit 2 & snap to 1.0 even though drop_after_visits == 1)!
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(4), &mut headless).unwrap();
    assert_eq!(store.load("reversal-pop"), Some(1), "mid-exit reversal must not double-count visit");
    assert_eq!(
        surface.run_in_runtime(|| handle.phase()),
        OverlayMotionPhase::Entering,
        "mid-exit reversal must animate smoothly rather than snapping past drop_after_visits"
    );

    // Complete close (unmount -> record_geometry(None)) and reopen -> Open #2 MUST use cached real
    // 460x340 (NOT clobbered by 80x28 size_hint!), and Visit #2 (> drop_after_visits=1) snaps to (0, 0)!
    surface.run_in_runtime(|| {
        traits.set::<ReducedMotion>(true);
        open.set(false);
    });
    surface.commit_to(nativeview_abi::FrameId(5), &mut headless).unwrap();
    surface.run_in_runtime(|| {
        handle.record_geometry(None);
        traits.set::<ReducedMotion>(false);
    });
    assert!(!surface.run_in_runtime(|| handle.is_mounted()));

    // Verify P2-2 on Open #2 with a fresh policy that doesn't drop on visit 2, AND verify visit 2 drop here:
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(6), &mut headless).unwrap();
    assert_eq!(store.load("reversal-pop"), Some(2));
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), (0.0, 0.0));
    assert_eq!(surface.run_in_runtime(|| handle.phase()), OverlayMotionPhase::Open);

    // P2-2 explicit check on Open #2 without visit drop: real cached 460x340 beats 80x28 size_hint!
    let open2_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let handle2_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let (o2c, h2c) = (Rc::clone(&open2_slot), Rc::clone(&handle2_slot));
    let mut s2 = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let open = Signal::new(false);
        o2c.set(Some(open));
        let h = use_overlay_motion_with(
            CopyProp::from_derived(move || open.get()),
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
                .size_hint(|| Some(OverlayGeometry::from_size(80.0, 28.0))),
        );
        h2c.set(Some(h));
        TraitScope::new(
            TraitOverrides::new()
                .with::<HostToolkit>(HostToolkit::Headless)
                .with::<ReducedMotion>(false),
            Node::new(),
        )
    });
    s2.commit_to(nativeview_abi::FrameId(1), &mut headless).unwrap();
    let o2 = open2_slot.get().unwrap();
    let h2 = handle2_slot.get().unwrap();
    s2.run_in_runtime(|| o2.set(true));
    s2.commit_to(nativeview_abi::FrameId(2), &mut headless).unwrap();
    let (open1_ms, _) = s2.run_in_runtime(|| h2.resolved_durations());
    s2.run_in_runtime(|| {
        h2.record_geometry(Some(OverlayGeometry::from_size(460.0, 340.0)));
        o2.set(false);
    });
    s2.commit_to(nativeview_abi::FrameId(3), &mut headless).unwrap();
    s2.run_in_runtime(|| {
        h2.record_geometry(None);
        o2.set(true);
    });
    s2.commit_to(nativeview_abi::FrameId(4), &mut headless).unwrap();
    let (open2_ms, _) = s2.run_in_runtime(|| h2.resolved_durations());
    assert!(
        open1_ms < 160.0 && open2_ms > 220.0,
        "Open #2 must keep real measured 460x340 over static 80x28 size_hint: open1={open1_ms} open2={open2_ms}"
    );
}

#[test]
fn resolve_visit_surface_filters_empty_and_omits_ephemeral_ids() {
    assert_eq!(
        resolve_visit_surface(Some("explicit".into()), Some("tid".into())).as_deref(),
        Some("explicit")
    );
    assert_eq!(
        resolve_visit_surface(Some("".into()), Some("tid".into())),
        None,
        "explicit empty visit_surface disables visit tracking"
    );
    assert_eq!(
        resolve_visit_surface(None, Some("tid".into())).as_deref(),
        Some("tid")
    );
    assert_eq!(resolve_visit_surface(None, Some("".into())), None);
    assert_eq!(resolve_visit_surface(None, None), None);
}
