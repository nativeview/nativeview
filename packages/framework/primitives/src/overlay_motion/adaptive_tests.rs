use std::cell::Cell;
use std::rc::Rc;

use nativeview_interop::traits::{HostToolkit, ReducedMotion, TraitOverrides};
use nativeview_reactive::{CopyProp, FlushMode, LocalSignal, ReactiveRuntime, Signal};
use nativeview_view::{Node, ReactiveSurface, TraitScope};

use super::*;
use crate::positioning::{Placement, Rect};

#[test]
fn adaptive_duration_scales_monotonically_from_tooltip_to_menu_to_popover() {
    let spec = AdaptiveDurationSpec::OVERLAY;
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let small = resolve_overlay_durations(&cfg, OverlayGeometry::from_size(80.0, 28.0), None, None, false);
    let medium = resolve_overlay_durations(&cfg, OverlayGeometry::from_size(220.0, 220.0), None, None, false);
    let large = resolve_overlay_durations(&cfg, OverlayGeometry::from_size(480.0, 360.0), None, None, false);

    assert!(small.0 >= spec.min_ms as f32 && small.0 < medium.0);
    assert!(medium.0 < large.0 && large.0 <= spec.max_ms as f32);
    assert!(small.1 >= spec.min_ms as f32 && small.1 <= medium.1 && medium.1 < large.1);
    assert!(large.1 <= large.0 && large.1 <= spec.max_ms as f32);
}

#[test]
fn warm_group_morph_scales_with_morph_delta_distance() {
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
    assert!(far.duration_ms() <= AdaptiveDurationSpec::OVERLAY.max_ms as f32);
    assert_eq!(far.frame(Placement::Top, false).opacity, 1.0);
    assert!((far.frame(Placement::Top, false).translate_x + 220.0).abs() < 1e-3);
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

    // Visit past drop_after_visits must resolve to 0 ms (never revived by spec.min_ms) and snap!
    let dropped = policy.resolve(5, MotionPreference::Full);
    assert_eq!(
        resolve_overlay_durations(&cfg, geom, None, Some(dropped), false),
        (0.0, 0.0)
    );

    let mut st = OverlayMotionState::new(false, cfg);
    assert!(!st.set_open_with_timing(true, false, None, geom, Some(dropped), None, true, 500.0));
    assert_eq!(st.phase(), OverlayMotionPhase::Open);
    assert_eq!(st.progress(), 1.0);
    assert_eq!(st.duration_ms(), 0.0);

    // Fixed (non-adaptive) config with VisitDecay also scales and snaps cleanly.
    let fixed = OverlayMotionConfig::STANDARD;
    let v1 = resolve_overlay_durations(&fixed, geom, None, Some(policy.resolve(1, MotionPreference::Full)), false);
    let v3 = resolve_overlay_durations(&fixed, geom, None, Some(policy.resolve(3, MotionPreference::Full)), false);
    let v5 = resolve_overlay_durations(&fixed, geom, None, Some(dropped), false);
    assert_eq!(v1, (150.0, 110.0));
    assert!(v3.0 < v1.0 && v3.1 < v1.1);
    assert_eq!(v5, (0.0, 0.0));
}

#[test]
fn reduced_motion_always_snaps_to_zero_ms_under_adaptive_and_visit_decay() {
    let cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    let geom = OverlayGeometry::from_size(480.0, 360.0).with_travel(200.0, 150.0);
    let visit = VisitDecayPolicy::new(1, 8).resolve(1, MotionPreference::Reduce);
    assert_eq!(
        resolve_overlay_durations(&cfg, geom, Some((-180.0, 0.0)), Some(visit), true),
        (0.0, 0.0)
    );

    let mut st = OverlayMotionState::new(false, cfg);
    st.set_reduced_motion(true);
    assert!(!st.set_open_with_timing(true, false, None, geom, Some(visit), None, true, 100.0));
    assert_eq!(st.phase(), OverlayMotionPhase::Open);
    assert_eq!(st.duration_ms(), 0.0);
    let f = st.frame(Placement::BottomStart, false);
    assert_eq!((f.opacity, f.scale, f.translate_x, f.translate_y), (1.0, 1.0, 0.0, 0.0));
}

#[test]
fn adaptive_mid_flight_reversal_is_c0_continuous_and_preserves_cached_size() {
    let mut cfg = OverlayMotionConfig::ADAPTIVE_STANDARD;
    cfg.rapid_window_ms = 0.0;
    let geom = OverlayGeometry::from_size(440.0, 320.0).with_travel(0.0, 60.0);
    let mut st = OverlayMotionState::new(false, cfg);

    assert!(st.set_open_with_timing(true, false, None, geom, None, None, true, 1_000.0));
    let enter_dur = st.duration_ms();
    assert!(enter_dur > 200.0);
    assert!(st.step(enter_dur * 0.45));
    let before_exit = st.frame(Placement::BottomStart, false);

    // Reverse Entering -> Exiting with ZERO geometry passed -> must reuse cached last non-zero size
    // and preserve exact C0 continuity!
    assert!(st.set_open_with_timing(false, false, None, OverlayGeometry::ZERO, None, None, true, 1_100.0));
    let after_exit = st.frame(Placement::BottomStart, false);
    assert!((after_exit.opacity - before_exit.opacity).abs() < 1e-4);
    assert!((after_exit.scale - before_exit.scale).abs() < 1e-4);
    assert!((after_exit.translate_y - before_exit.translate_y).abs() < 1e-3);
    let exit_dur = st.duration_ms();
    assert!(
        exit_dur > AdaptiveDurationSpec::OVERLAY.min_ms as f32 + 30.0,
        "exit must reuse cached large geometry instead of collapsing to min_ms: {exit_dur}"
    );

    // Reverse Exiting -> Entering mid-flight -> C0-continuous again.
    assert!(st.step(exit_dur * 0.3));
    let before_reopen = st.frame(Placement::BottomStart, false);
    assert!(before_reopen.opacity < after_exit.opacity);
    assert!(st.set_open_with_timing(true, false, None, OverlayGeometry::ZERO, None, None, true, 1_200.0));
    let after_reopen = st.frame(Placement::BottomStart, false);
    assert!((after_reopen.opacity - before_reopen.opacity).abs() < 1e-4);
    assert!((after_reopen.scale - before_reopen.scale).abs() < 1e-4);
    assert!((after_reopen.translate_y - before_reopen.translate_y).abs() < 1e-3);
}

#[test]
fn adaptive_burst_gating_and_non_finite_geometry_safety() {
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
        assert!((spec.min_ms as f32..=spec.max_ms as f32).contains(&en));
        assert!((spec.min_ms as f32..=en).contains(&ex));
    }

    // Rect center-to-center geometry sanitization with non-finite coordinates.
    let safe = OverlayGeometry::from_rects(
        Rect::new(f32::NAN, 10.0, -5.0, 20.0),
        Rect::new(100.0, 50.0, 240.0, 120.0),
    );
    assert_eq!((safe.width, safe.height, safe.travel.0), (240.0, 120.0, 0.0));
    assert!(safe.travel.1.is_finite());

    // Burst gating: 0 -> 1.0x, 1 -> 0.65x, 2 -> 0.40x, 4+ -> instant snap.
    let geom = OverlayGeometry::from_size(400.0, 300.0);
    let mut st = OverlayMotionState::new(false, cfg);
    assert!(st.set_open_with_timing(true, false, None, geom, None, None, true, 1_000.0));
    let d0 = st.duration_ms();
    assert!(st.set_open_with_timing(false, false, None, geom, None, None, true, 1_050.0));
    let d1 = st.duration_ms();
    assert!(d1 < d0);
    assert!(st.set_open_with_timing(true, false, None, geom, None, None, true, 1_100.0));
    let d2 = st.duration_ms();
    assert!(d2 < d0 * 0.5);
    assert!(st.set_open_with_timing(false, false, None, geom, None, None, true, 1_150.0));
    assert!(!st.set_open_with_timing(true, false, None, geom, None, None, true, 1_200.0));
    assert_eq!((st.burst_count(), st.phase(), st.duration_ms()), (4, OverlayMotionPhase::Open, 0.0));
}

#[test]
fn ambient_context_precedence_opt_out_and_hook_visit_decay() {
    let custom_spec = AdaptiveDurationSpec {
        min_ms: 140,
        max_ms: 360,
        ..AdaptiveDurationSpec::OVERLAY
    };
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        assert_eq!(use_overlay_motion_adaptive(), None);
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        assert_eq!(use_overlay_motion_adaptive(), Some(AdaptiveDurationSpec::OVERLAY));

        // Per-config adaptive overrides ambient context.
        let mut st = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD.with_adaptive(custom_spec));
        let large = OverlayGeometry::from_size(600.0, 500.0).with_travel(300.0, 300.0);
        assert!(st.set_open_with_timing(
            true,
            false,
            None,
            large,
            None,
            use_overlay_motion_adaptive(),
            true,
            100.0,
        ));
        assert_eq!(st.duration_ms(), 360.0);

        // Explicit fixed opt-out clears ambient adaptive spec.
        provide_overlay_motion_fixed();
        assert_eq!(use_overlay_motion_adaptive(), None);
    });

    // Reactive hook end-to-end: ambient adaptive + VisitDecayContext + cached exit geometry.
    let store = MemoryVisitStore::default();
    let policy = VisitDecayPolicy::new(1, 2);
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let handle_slot: Rc<Cell<Option<OverlayMotionHandle>>> = Rc::new(Cell::new(None));
    let size_slot: Rc<Cell<Option<LocalSignal<Option<OverlayGeometry>>>>> = Rc::new(Cell::new(None));
    let (open_cap, handle_cap, size_cap) = (
        Rc::clone(&open_slot),
        Rc::clone(&handle_slot),
        Rc::clone(&size_slot),
    );
    let store_in = store.clone();
    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        provide_visit_decay(VisitDecayContext::new(store_in.clone(), policy));
        let open = Signal::new(false);
        let live_geom = LocalSignal::new(Some(OverlayGeometry::from_size(460.0, 340.0)));
        open_cap.set(Some(open));
        size_cap.set(Some(live_geom));
        let handle = use_overlay_motion_with(
            CopyProp::from_derived(move || open.get()),
            OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
                .geometry(move || live_geom.get())
                .visit_surface("hook-popover"),
        );
        handle_cap.set(Some(handle));
        TraitScope::new(
            TraitOverrides::new()
                .with::<HostToolkit>(HostToolkit::Headless)
                .with::<ReducedMotion>(false),
            Node::new(),
        )
    });
    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(nativeview_abi::FrameId(1), &mut headless).unwrap();
    let open = open_slot.get().unwrap();
    let handle = handle_slot.get().unwrap();
    let live_geom = size_slot.get().unwrap();

    // Visit 1 open (460x340): adaptive enter > 220 ms.
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(2), &mut headless).unwrap();
    let (v1_enter, v1_exit) = surface.run_in_runtime(|| handle.resolved_durations());
    assert_eq!(store.load("hook-popover"), Some(1));
    assert!(v1_enter > 220.0 && v1_exit > 170.0, "v1=({v1_enter}, {v1_exit})");

    // Clear live geometry before close -> exit must still use cached 460x340!
    surface.run_in_runtime(|| {
        live_geom.set(None);
        open.set(false);
    });
    surface.commit_to(nativeview_abi::FrameId(3), &mut headless).unwrap();
    let (_, v1_exit_after) = surface.run_in_runtime(|| handle.resolved_durations());
    assert_eq!(v1_exit_after, v1_exit, "exit must reuse cached non-zero measured size");

    // Visit 2 open: decayed below visit 1.
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(4), &mut headless).unwrap();
    let (v2_enter, _) = surface.run_in_runtime(|| handle.resolved_durations());
    assert_eq!(store.load("hook-popover"), Some(2));
    assert!(v2_enter > 0.0 && v2_enter < v1_enter, "v2={v2_enter} v1={v1_enter}");

    // Visit 3 open (past drop_after_visits=2): snaps to (0, 0).
    surface.run_in_runtime(|| open.set(false));
    surface.commit_to(nativeview_abi::FrameId(5), &mut headless).unwrap();
    surface.run_in_runtime(|| open.set(true));
    surface.commit_to(nativeview_abi::FrameId(6), &mut headless).unwrap();
    assert_eq!(store.load("hook-popover"), Some(3));
    assert_eq!(surface.run_in_runtime(|| handle.resolved_durations()), (0.0, 0.0));
}
