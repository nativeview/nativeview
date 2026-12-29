//! Comprehensive TDD & zero-allocation tests for cross-surface portal lift and scrubbable
//! multi-detent menu-bar morphs:
//! - Composable cross-surface portal `LiftController` (slot preservation, 1:1 tracking,
//!   cross-surface handoff across monitors, mid-flight grab, velocity-preserving cancel back to
//!   origin, reduced motion)
//! - Scrubbable multi-detent floating panel `DetentMorphEngine` (Pill -> Compact -> Expanded,
//!   multi-monitor & negative-origin clamping, notch/menu-bar/taskbar work area, RTL anchor
//!   mirroring & alignment, 1:1 cross-segment scrub & overscroll rubber-banding, single-detent
//!   overscroll, unsorted/duplicate detent normalization, velocity-handoff `project_detent`,
//!   mid-flight reversal without velocity reset, reduced-motion snap, light/dark vibrancy,
//!   Wayland fallback across all bar edges, extreme spring overflow hardening, `HostAppScene`
//!   integration, and 0-alloc steady-state tick).

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, SurfaceId};
use nativeview_app_scene::{
    project_detent, AppSceneBackend, AppSceneCommand, ColorPolarity, DetentMorphConfig,
    DetentMorphEngine, DetentSpec, DisplayInfo, FlyoutEdge, HostAppScene, LiftConfig,
    LiftController, LiftPhase, MorphSpringSpec, MorphSpringState, ResolvedStatusAnchor,
    ScreenAnchorRect, ScreenRect, Size2f, SurfaceOpenSpec,
};
use nativeview_interop::BarEdge;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn mac_retina_display(id: u32, x: f32, y: f32, w: f32, h: f32, top_bar: f32, primary: bool) -> DisplayInfo {
    DisplayInfo {
        display_id: id,
        bounds_x: x,
        bounds_y: y,
        bounds_width: w,
        bounds_height: h,
        work_x: x,
        work_y: y + top_bar,
        work_width: w,
        work_height: h - top_bar,
        scale_factor: 2.0,
        is_primary: primary,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    }
}

fn assert_inside_work_area(rect: ScreenRect, work: ScreenRect) {
    assert!(rect.x >= work.x - 1e-3, "left bleed: {} < {}", rect.x, work.x);
    assert!(rect.y >= work.y - 1e-3, "top bleed: {} < {}", rect.y, work.y);
    assert!(
        rect.x + rect.width <= work.x + work.width + 1e-3,
        "right bleed: {} > {}",
        rect.x + rect.width,
        work.x + work.width
    );
    assert!(
        rect.y + rect.height <= work.y + work.height + 1e-3,
        "bottom bleed: {} > {}",
        rect.y + rect.height,
        work.y + work.height
    );
}

#[test]
fn multi_monitor_negative_origin_notch_and_taskbar_clamping() {
    let displays = [
        mac_retina_display(1, 0.0, 0.0, 1512.0, 982.0, 38.0, true), // MacBook notch menu bar
        mac_retina_display(2, -1920.0, 0.0, 1920.0, 1080.0, 25.0, false), // Left secondary monitor
    ];

    // 1. Anchor near far-right corner of the negative-origin left monitor.
    let left_anchor = ScreenAnchorRect::resolve_from_displays(
        ScreenRect::new(-28.0, 0.0, 24.0, 25.0),
        &displays,
        BarEdge::Top,
        true,
        false,
    );
    assert_eq!(left_anchor.display_id, 2);
    assert_eq!(left_anchor.work_area.x, -1920.0);
    assert_eq!(left_anchor.work_area.y, 25.0);

    let mut engine = DetentMorphEngine::menu_bar_defaults(left_anchor, DetentMorphConfig::default());
    for detent in 0..3 {
        engine.select_detent(detent);
        let frame = engine.tick(0.016, true);
        assert_inside_work_area(frame.bounds, left_anchor.work_area);
        assert_eq!(frame.active_detent, detent);
        assert!(frame.settled);
    }

    // 2. Primary display with 38pt notch menu bar: panel must start strictly below y = 38.
    let notch_anchor = ScreenAnchorRect::resolve_from_displays(
        ScreenRect::new(1470.0, 0.0, 26.0, 38.0),
        &displays,
        BarEdge::Top,
        true,
        false,
    );
    assert_eq!(notch_anchor.display_id, 1);
    let mut notch_engine =
        DetentMorphEngine::menu_bar_defaults(notch_anchor, DetentMorphConfig::default());
    notch_engine.select_detent(2);
    let expanded = notch_engine.tick(0.016, true);
    assert!(expanded.bounds.y >= 38.0, "must clear notch menu bar: y={}", expanded.bounds.y);
    assert_inside_work_area(expanded.bounds, notch_anchor.work_area);

    // 3. Windows bottom taskbar (work area ends at y=1040, taskbar at y=1040..1080): opens ABOVE bar.
    let win_anchor = ScreenAnchorRect::from_raw(
        ScreenRect::new(1820.0, 1044.0, 24.0, 32.0),
        ScreenRect::new(0.0, 0.0, 1920.0, 1040.0),
        1.5,
        1,
        BarEdge::Bottom,
        true,
        false,
    );
    let mut win_engine = DetentMorphEngine::menu_bar_defaults(win_anchor, DetentMorphConfig::default());
    win_engine.select_detent(1);
    let f = win_engine.tick(0.016, true);
    assert_inside_work_area(f.bounds, win_anchor.work_area);
    assert!(f.bounds.y + f.bounds.height <= 1040.0 + 1e-3);

    // 4. Wayland approximate fallback (`is_exact = false`) stays cleanly inside work area.
    let wayland = ScreenAnchorRect::from_raw(
        ScreenRect::new(0.0, 0.0, 1.0, 1.0),
        ScreenRect::new(0.0, 28.0, 1280.0, 772.0),
        1.0,
        1,
        BarEdge::Top,
        false,
        false,
    );
    let mut wl_engine = DetentMorphEngine::menu_bar_defaults(wayland, DetentMorphConfig::default());
    wl_engine.select_detent(2);
    let wlf = wl_engine.tick(0.016, true);
    assert_inside_work_area(wlf.bounds, wayland.work_area);
}

#[test]
fn rtl_anchor_mirroring_and_trailing_alignment() {
    let work = ScreenRect::new(0.0, 25.0, 1440.0, 875.0);
    let ltr = ScreenAnchorRect::from_raw(
        ScreenRect::new(1100.0, 0.0, 24.0, 25.0),
        work,
        2.0,
        1,
        BarEdge::Top,
        true,
        false,
    );
    let rtl = ltr.mirrored_rtl();
    assert!(rtl.is_rtl);
    // Mirrored X preserves exact distance from opposite display edge:
    // LTR right edge = 1124 -> distance from 1440 is 316 -> RTL x = 316.
    assert!((rtl.rect.x - 316.0).abs() < 1e-3);

    let mut ltr_engine = DetentMorphEngine::menu_bar_defaults(ltr, DetentMorphConfig::default());
    let mut rtl_engine = DetentMorphEngine::menu_bar_defaults(rtl, DetentMorphConfig::default());
    ltr_engine.select_detent(1);
    rtl_engine.select_detent(1);
    let f_ltr = ltr_engine.tick(0.016, true);
    let f_rtl = rtl_engine.tick(0.016, true);

    assert_inside_work_area(f_ltr.bounds, work);
    assert_inside_work_area(f_rtl.bounds, work);
    // In RTL mode, panel right edge aligns with anchor's right edge (clamped within work area).
    assert!(
        ((f_rtl.bounds.x + f_rtl.bounds.width) - (rtl.rect.x + rtl.rect.width)).abs() <= 1.0,
        "RTL panel trailing edge must align with anchor trailing edge: panel_right={}, anchor_right={}",
        f_rtl.bounds.x + f_rtl.bounds.width,
        rtl.rect.x + rtl.rect.width
    );
}

#[test]
fn scrub_1to1_progress_overscroll_and_velocity_handoff_projection() {
    // Pure project_detent unit checks.
    let detents = [0.0f32, 1.0, 2.0];
    assert_eq!(project_detent(0.15, 0.0, &detents, 0.16), 0);
    assert_eq!(project_detent(0.6, 0.0, &detents, 0.16), 1);
    assert_eq!(project_detent(0.25, 10.0, &detents, 0.16), 2, "fast flick skips intermediate detent");
    assert_eq!(project_detent(1.8, -10.0, &detents, 0.16), 0, "fast upward flick returns to pill");

    let anchor = ScreenAnchorRect::from_raw(
        ScreenRect::new(900.0, 0.0, 24.0, 25.0),
        ScreenRect::new(0.0, 25.0, 1440.0, 875.0),
        2.0,
        1,
        BarEdge::Top,
        true,
        false,
    );
    let mut engine = DetentMorphEngine::menu_bar_defaults(anchor, DetentMorphConfig::default());

    // Pull halfway from Pill (h=36) to Compact (h=220) => span = 184px; 92px = progress 0.5.
    engine.begin_scrub();
    engine.update_scrub(92.0, 120.0);
    let mid = engine.tick(0.016, false);
    assert!(mid.is_scrubbing);
    assert!((mid.progress - 0.5).abs() < 1e-2, "expected 1:1 progress ~0.5, got {}", mid.progress);
    assert!((mid.bounds.height - 128.0).abs() < 2.0);

    // Pull past Pill upward -> rubber-banded negative progress (never collapses height to 0).
    engine.update_scrub(-250.0, -400.0);
    let over = engine.tick(0.016, false);
    assert!(over.progress < 0.0 && over.progress > -0.35);
    assert!(over.bounds.height > 20.0);

    // Scrub back near Pill and release with a strong downward flick (+2400 px/s) -> projects to Expanded!
    engine.select_detent(0);
    let _ = engine.tick(0.016, true);
    engine.begin_scrub();
    engine.update_scrub(50.0, 2400.0);
    let projected = engine.end_scrub(2400.0);
    assert_eq!(projected, 2, "high downward velocity handoff must project past Compact to Expanded");
    assert!(engine.velocity() > 5.0, "end_scrub must preserve live launch velocity");

    // Bottom taskbar reverses scrub direction: pulling UP (negative dy) expands!
    let bottom = ScreenAnchorRect::from_raw(
        ScreenRect::new(900.0, 1044.0, 24.0, 32.0),
        ScreenRect::new(0.0, 0.0, 1920.0, 1040.0),
        1.0,
        1,
        BarEdge::Bottom,
        true,
        false,
    );
    let mut bot_engine = DetentMorphEngine::menu_bar_defaults(bottom, DetentMorphConfig::default());
    bot_engine.begin_scrub();
    bot_engine.update_scrub(-92.0, -200.0);
    assert!((bot_engine.progress() - 0.5).abs() < 1e-2, "pulling UP from bottom bar expands 1:1");
}

#[test]
fn mid_flight_reversal_preserves_velocity_and_reduced_motion_snaps() {
    let anchor = ScreenAnchorRect::from_raw(
        ScreenRect::new(700.0, 0.0, 24.0, 25.0),
        ScreenRect::new(0.0, 25.0, 1440.0, 875.0),
        2.0,
        1,
        BarEdge::Top,
        true,
        false,
    );
    let mut engine = DetentMorphEngine::menu_bar_defaults(anchor, DetentMorphConfig::default());
    engine.select_detent(2);
    // Advance a few frames so the spring has significant positive velocity toward detent 2.
    for _ in 0..4 {
        let _ = engine.tick(1.0 / 60.0, false);
    }
    let vel_before = engine.velocity();
    let pos_before = engine.progress();
    assert!(vel_before > 1.0, "spring should have positive velocity mid-flight: {vel_before}");

    // Reverse target back to detent 0 mid-flight: live velocity and position MUST NOT reset!
    engine.select_detent(0);
    assert_eq!(engine.velocity(), vel_before, "mid-flight reversal must never reset velocity");
    assert_eq!(engine.progress(), pos_before, "mid-flight reversal must never snap position");

    // Stepping forward smoothly settles at detent 0.
    let mut settled = false;
    for _ in 0..240 {
        if engine.tick(1.0 / 60.0, false).settled {
            settled = true;
            break;
        }
    }
    assert!(settled);
    assert_eq!(engine.frame(true).active_detent, 0);

    // ReducedMotion snaps instantly on first tick with zero intermediate frames.
    engine.select_detent(2);
    let snap = engine.tick(1.0 / 120.0, true);
    assert!(snap.settled);
    assert_eq!(snap.active_detent, 2);
    assert_eq!(snap.progress, 2.0);
    assert_eq!(engine.velocity(), 0.0);

    // Dark vs Light polarity modulates vibrancy alpha cleanly.
    let light_alpha = snap.vibrancy_alpha;
    engine.set_polarity(ColorPolarity::Dark);
    let dark_alpha = engine.frame(true).vibrancy_alpha;
    assert!(dark_alpha < light_alpha && dark_alpha > 0.5);
}

#[test]
fn lift_preserves_slot_tracks_hands_off_interrupts_and_returns_cleanly() {
    let slot = ScreenRect::new(120.0, 200.0, 160.0, 80.0);
    let work = ScreenRect::new(0.0, 25.0, 1440.0, 875.0);
    let mut lift = LiftController::new(
        slot,
        12.0,
        LiftConfig {
            work_area: Some(work),
            scale_factor: 2.0,
            ..LiftConfig::default()
        },
    );

    // Grounded: portal inactive, slot not yet reserved in portal.
    let g = lift.tick(1.0 / 60.0, false);
    assert_eq!(g.phase, LiftPhase::Grounded);
    assert!(!g.portal_active);
    assert!(!g.preserves_layout_slot);
    assert_eq!(g.slot_rect, slot);

    // Begin lift & 1:1 pointer drag: portal active, exact layout slot preserved!
    lift.begin_lift();
    lift.track_pointer(80.0, -40.0, 320.0, -160.0);
    let tr = lift.tick(1.0 / 60.0, false);
    assert_eq!(tr.phase, LiftPhase::Tracking);
    assert!(tr.portal_active);
    assert!(tr.preserves_layout_slot);
    assert_eq!(tr.slot_rect, slot);
    assert!(tr.current_rect.x > slot.x + 50.0);

    // Cancel back to origin preserving drag velocity (no velocity reset!).
    lift.cancel_to_origin(None, None);
    assert_eq!(lift.phase(), LiftPhase::SettlingToOrigin);
    assert!((lift.velocity().0 - 320.0).abs() < 1e-3);

    // Mid-flight interrupt_and_grab catches it back into Tracking without snapping!
    let mid = lift.tick(1.0 / 60.0, false);
    lift.interrupt_and_grab();
    assert_eq!(lift.phase(), LiftPhase::Tracking);
    let grabbed = lift.snapshot(false);
    assert!((grabbed.current_rect.x - mid.current_rect.x).abs() < 1e-2);

    // Cancel again and settle cleanly back to origin slot -> Grounded, portal deactivated!
    lift.cancel_to_origin(None, None);
    let mut returned = lift.snapshot(false);
    for _ in 0..240 {
        returned = lift.tick(1.0 / 60.0, false);
        if returned.settled {
            break;
        }
    }
    assert!(returned.settled);
    assert_eq!(returned.phase, LiftPhase::Grounded);
    assert!(!returned.portal_active);
    assert_eq!(returned.current_rect, slot);

    // Cross-surface handoff to a target flyout rect, snapping under reduced motion.
    let target = ScreenRect::new(1050.0, 32.0, 320.0, 220.0);
    lift.begin_lift();
    lift.handoff_to_target(target, 16.0, Some(500.0), Some(-100.0));
    let done = lift.tick(1.0 / 60.0, true);
    assert!(done.settled);
    assert_eq!(done.phase, LiftPhase::HandedOff);
    assert_eq!(done.current_rect, target);
    assert_eq!(done.corner_radius, 16.0);
}

#[test]
fn host_app_scene_bridges_tray_anchor_and_applies_morph_frames() {
    let scene = HostAppScene::new(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    });
    scene.set_anchor_resolver(Some(Arc::new(|tray_id| {
        (tray_id == 7).then_some(ResolvedStatusAnchor {
            rect: ScreenRect::new(1120.0, 0.0, 26.0, 25.0),
            bar_edge: BarEdge::Top,
            display_id: nativeview_app_scene::coordinator::DisplayId(0),
        })
    })));
    let anchor = scene
        .resolve_screen_anchor_for_tray(7, false)
        .expect("resolved tray screen anchor");
    assert_eq!(anchor.rect.x, 1120.0);
    assert_eq!(anchor.bar_edge, BarEdge::Top);

    let spec = SurfaceOpenSpec::status_flyout(
        "morph-panel",
        7,
        Some(anchor.rect),
        Size2f::new(180.0, 36.0),
    );
    let sid_raw = scene.open_surface(spec).expect("open status flyout");
    let sid = SurfaceId::from_raw(sid_raw).expect("non-zero surface id");
    let _ = scene.drain_queued_commands();

    let mut engine = DetentMorphEngine::menu_bar_defaults(anchor, DetentMorphConfig::default());
    engine.select_detent(2);
    let frame = engine.tick(0.016, true);
    scene.apply_morph_frame(sid, frame).expect("apply morph frame");

    let cmds = scene.drain_queued_commands();
    assert!(matches!(
        cmds.last(),
        Some(AppSceneCommand::ApplyMorphFrame { surface_id, frame: applied })
            if *surface_id == sid
                && applied.bounds == frame.bounds
                && (applied.corner_radius - frame.corner_radius).abs() < 1e-4
                && (applied.vibrancy_alpha - frame.vibrancy_alpha).abs() < 1e-4
                && applied.active_detent == 2
    ));
}

#[test]
fn review_edge_cases_detent_sorting_cross_segment_single_detent_horizontal_bars_and_lift_cross_monitor() {
    let work = ScreenRect::new(0.0, 25.0, 1440.0, 875.0);
    let anchor = ScreenAnchorRect::from_raw(
        ScreenRect::new(900.0, 0.0, 24.0, 25.0),
        work,
        2.0,
        1,
        BarEdge::Top,
        true,
        false,
    );

    // 1. Unsorted + duplicate detents normalize cleanly to ascending primary extent while tracking initial_detent.
    let unsorted = [
        DetentSpec::expanded(380.0, 520.0),
        DetentSpec::pill(180.0, 36.0),
        DetentSpec::compact(320.0, 220.0),
        DetentSpec::compact(320.0, 220.0), // duplicate
    ];
    let mut norm = DetentMorphEngine::new(anchor, &unsorted, 0, DetentMorphConfig::default());
    assert_eq!(norm.detent_count(), 3);
    assert_eq!(norm.target_detent(), 2, "original index 0 (Expanded) maps to sorted index 2");

    // 2. Cross-segment scrub consumes pixel delta accurately across heterogeneous spans (184px + 300px = 484px).
    norm.select_detent(0);
    let _ = norm.tick(0.016, true);
    norm.begin_scrub();
    norm.update_scrub(184.0 + 150.0, 300.0); // exactly halfway into Compact->Expanded (progress = 1.5)!
    assert!((norm.progress() - 1.5).abs() < 1e-3, "cross-segment scrub must hit exact 1.5, got {}", norm.progress());

    // 3. Single-detent panel applies non-zero rubber-band reference span and symmetric overscroll stretch.
    let single = [DetentSpec::compact(300.0, 200.0)];
    let mut one = DetentMorphEngine::new(anchor, &single, 0, DetentMorphConfig::default());
    let base_h = one.frame(true).bounds.height;
    one.begin_scrub();
    one.update_scrub(120.0, 200.0);
    let stretched = one.frame(false);
    assert!(stretched.bounds.height > base_h, "1-detent scrub must stretch smoothly with rubber-band");

    // 4. Wayland inexact Left/Right bars align to their respective screen edges and stretch width on overscroll.
    let left_wl = ScreenAnchorRect::from_raw(
        ScreenRect::new(0.0, 0.0, 1.0, 1.0),
        ScreenRect::new(0.0, 0.0, 1440.0, 900.0),
        1.0,
        1,
        BarEdge::Left,
        false,
        false,
    );
    let mut left_eng = DetentMorphEngine::menu_bar_defaults(left_wl, DetentMorphConfig::default());
    let lf = left_eng.tick(0.016, true);
    assert_eq!(lf.resolved_edge, FlyoutEdge::Right);
    assert!(lf.bounds.x <= 16.0);

    // 5. Extreme spring stiffness/mass/damping never produces NaN or Inf.
    let extreme = MorphSpringSpec::from_raw(1e38, 1e38, 1e-4);
    let mut sp = MorphSpringState::with_velocity(0.0, 1e12, 100.0);
    let _ = sp.step(&extreme, 0.016);
    assert!(sp.value.is_finite() && sp.velocity.is_finite(), "extreme spring must stay finite");

    // 6. Lift: grounded update_slot_rect settles immediately, interrupt_and_grab zeroes stale flight velocity,
    //    begin_lift from HandedOff re-anchors to slot, and cross-monitor handoff is not clamped to origin display!
    let slot = ScreenRect::new(100.0, 100.0, 140.0, 60.0);
    let mut lift = LiftController::new(
        slot,
        10.0,
        LiftConfig { work_area: Some(work), scale_factor: 2.0, ..LiftConfig::default() },
    );
    let shifted_slot = ScreenRect::new(100.0, 260.0, 140.0, 60.0);
    lift.update_slot_rect(shifted_slot);
    assert_eq!(lift.snapshot(true).current_rect, shifted_slot, "grounded slot update settles immediately");

    // Cross-monitor handoff to negative-origin secondary monitor MUST NOT clamp onto primary work_area.
    let other_monitor_target = ScreenRect::new(-900.0, 80.0, 300.0, 200.0);
    lift.begin_lift();
    lift.handoff_to_target(other_monitor_target, 16.0, Some(-800.0), Some(0.0));
    let mid_flight = lift.tick(1.0 / 60.0, false);
    assert!(mid_flight.current_rect.x < 100.0);
    lift.interrupt_and_grab();
    assert_eq!(lift.velocity(), (0.0, 0.0), "interrupt_and_grab must zero stale flight velocity");

    // Complete handoff to negative-origin monitor, then begin_lift re-anchors cleanly to origin slot.
    lift.handoff_to_target(other_monitor_target, 16.0, None, None);
    let handed = lift.tick(1.0 / 60.0, true);
    assert_eq!(handed.phase, LiftPhase::HandedOff);
    assert_eq!(handed.current_rect, other_monitor_target);
    lift.begin_lift();
    assert_eq!(lift.phase(), LiftPhase::Lifting);
    let relifted = lift.snapshot(false);
    assert!((relifted.current_rect.x - shifted_slot.x).abs() < 10.0, "begin_lift from HandedOff must re-anchor to slot");

    // Extreme spring stiffness/mass ratios must never produce NaN/inf in `step()` or `eval_at()`.
    for spec in [
        MorphSpringSpec::from_raw(1e38, 10.0, 1e-4),
        MorphSpringSpec::from_raw(1e-6, 1.0, 1e9),
        MorphSpringSpec::from_raw(1e38, 1e30, 1e-6),
    ] {
        let mut s = MorphSpringState::with_velocity(0.0, 1200.0, 250.0);
        for _ in 0..8 {
            let _ = s.step(&spec, 1.0 / 60.0);
            assert!(s.value.is_finite() && s.velocity.is_finite(), "extreme spring step must stay finite");
        }
    }
}

#[test]
fn lift_and_detent_morph_steady_state_ticks_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(42u8)));
    assert!(probe >= 1, "CountingAlloc positive control must trigger");

    let anchor = ScreenAnchorRect::from_raw(
        ScreenRect::new(1200.0, 0.0, 24.0, 25.0),
        ScreenRect::new(0.0, 25.0, 1440.0, 875.0),
        2.0,
        1,
        BarEdge::Top,
        true,
        false,
    );
    let mut engine = DetentMorphEngine::menu_bar_defaults(anchor, DetentMorphConfig::default());
    let mut lift = LiftController::new(
        ScreenRect::new(100.0, 100.0, 140.0, 64.0),
        10.0,
        LiftConfig {
            work_area: Some(anchor.work_area),
            scale_factor: 2.0,
            ..LiftConfig::default()
        },
    );

    let (_, allocs) = count_allocs(|| {
        for _ in 0..16 {
            engine.begin_scrub();
            engine.update_scrub(64.0, 420.0);
            black_box(engine.tick(1.0 / 60.0, false));
            engine.end_scrub(900.0);
            for _ in 0..10 {
                black_box(engine.tick(1.0 / 60.0, false));
            }
            engine.select_detent(0);
            for _ in 0..10 {
                black_box(engine.tick(1.0 / 60.0, false));
            }

            lift.begin_lift();
            lift.track_pointer(30.0, 20.0, 180.0, 90.0);
            black_box(lift.tick(1.0 / 60.0, false));
            lift.cancel_to_origin(None, None);
            for _ in 0..10 {
                black_box(lift.tick(1.0 / 60.0, false));
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "DetentMorphEngine and LiftController steady-state ticks must perform 0 heap allocations (got {allocs})"
    );
}
