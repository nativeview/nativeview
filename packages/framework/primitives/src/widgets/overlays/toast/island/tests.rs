use nativeview_abi::DisplayCutout;
use nativeview_interop::SafeAreaInsets;

use super::*;

#[test]
fn resolves_dynamic_island_notch_punch_hole_and_none() {
    let di = DisplayCutout::dynamic_island(393.0);
    let di_geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        56.0,
    );
    assert_eq!(di_geom.anchor, IslandToastAnchor::DynamicIsland);
    assert_eq!(di_geom.collapsed.width, 126.0);
    assert_eq!(di_geom.collapsed.height, 37.0);
    assert_eq!(di_geom.expanded.y, di_geom.collapsed.y);
    assert!(di_geom.content_top_inset >= 37.0);

    let notch = DisplayCutout::macbook_notch(1280.0);
    let notch_geom = resolve_island_geometry(
        notch,
        SafeAreaInsets::new(37.0, 0.0, 0.0, 0.0),
        1280.0,
        340.0,
        56.0,
    );
    assert_eq!(notch_geom.anchor, IslandToastAnchor::TopNotch);
    assert!(notch_geom.expanded.y >= 37.0 + CUTOUT_AVOIDANCE_MARGIN_PT);

    let ph = DisplayCutout::android_punch_hole(412.0);
    let ph_geom = resolve_island_geometry(
        ph,
        SafeAreaInsets::new(24.0, 0.0, 0.0, 0.0),
        412.0,
        340.0,
        56.0,
    );
    assert_eq!(ph_geom.anchor, IslandToastAnchor::FloatingAvoidingCutout);
    let ph_rect = ph.rects()[0];
    assert!(
        !ph_rect.intersects_with_margin(
            ph_geom.expanded.x,
            ph_geom.expanded.y,
            ph_geom.expanded.width,
            ph_geom.expanded.height,
            0.0,
        ),
        "floating toast must not collide with Android punch-hole rect"
    );

    let none_geom = resolve_island_geometry(
        DisplayCutout::NONE,
        SafeAreaInsets::ZERO,
        1280.0,
        340.0,
        56.0,
    );
    assert_eq!(none_geom.anchor, IslandToastAnchor::FloatingTopCenter);
    assert!((none_geom.expanded.x - (1280.0 - 340.0) * 0.5).abs() < 0.01);
}

#[test]
fn spring_morph_mid_flight_retargeting_and_swipe_up_dismiss() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom1 = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        320.0,
        52.0,
    );
    let geom2 = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        356.0,
        82.0,
    );

    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom1, true);
    assert_eq!(phys.phase(), IslandToastPhase::Expanding);
    assert_eq!(phys.frame().width, 126.0);

    // Step 4 frames (~66ms) — mid-flight!
    for _ in 0..4 {
        assert!(phys.step(1.0 / 60.0));
    }
    let mid_w = phys.frame().width;
    assert!(mid_w > 126.0 && mid_w < geom1.expanded.width);

    // Retarget to toast 2 mid-flight: width must continue smoothly without jumping back to 126pt!
    phys.present(2, geom2, true);
    assert_eq!(phys.active_id(), Some(2));
    assert!((phys.frame().width - mid_w).abs() < 0.01);

    // Step until settled Open.
    for _ in 0..180 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    assert!((phys.frame().width - geom2.expanded.width).abs() < 1.0);

    // Swipe up past threshold -> launches collapse back to Dynamic Island pill.
    phys.begin_drag(80.0, 0);
    phys.update_drag(-15.0, 65.0, 16);
    phys.update_drag(-36.0, 44.0, 32);
    assert!(phys.end_drag());
    assert_eq!(phys.phase(), IslandToastPhase::Collapsing);

    for _ in 0..180 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Hidden);
    assert!(!phys.is_mounted());
}

#[test]
fn reduced_motion_crossfades_in_place_without_morphing_geometry() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );

    let mut phys = IslandToastPhysics::new();
    phys.set_reduced_motion(true);
    phys.present(1, geom, true);
    assert_eq!(phys.frame().width, geom.expanded.width);
    assert_eq!(phys.frame().height, geom.expanded.height);
    assert_eq!(phys.frame().opacity, 0.0);

    for _ in 0..90 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    assert!((phys.frame().opacity - 1.0).abs() < 0.02);

    phys.dismiss(0.0, true);
    assert_eq!(
        phys.frame().width,
        geom.expanded.width,
        "reduced motion must not shrink geometry"
    );
    for _ in 0..90 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Hidden);
}

#[test]
fn reduced_motion_sub_threshold_or_cancelled_drag_snaps_back_to_rest() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.set_reduced_motion(true);
    phys.present(1, geom, true);
    let settle = |phys: &mut IslandToastPhysics| {
        for _ in 0..90 {
            if !phys.step(1.0 / 60.0) {
                break;
            }
        }
    };
    settle(&mut phys);
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    let rest_y = phys.frame().y;

    // Slow sub-threshold upward drag, then release: no dismissal and no residual offset.
    phys.begin_drag(80.0, 0);
    phys.update_drag(-12.0, 68.0, 400);
    assert!((phys.frame().y - (rest_y - 12.0)).abs() < 0.01);
    assert!(!phys.end_drag());
    assert_eq!(
        phys.frame().y,
        rest_y,
        "released drag snaps to rest under reduced motion"
    );
    settle(&mut phys);
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    assert_eq!(phys.frame().y, rest_y);

    // Downward rubber-band pull, then pointer cancel.
    phys.begin_drag(80.0, 1000);
    phys.update_drag(40.0, 120.0, 1100);
    assert!(phys.frame().y > rest_y);
    phys.cancel_drag(true);
    assert_eq!(
        phys.frame().y,
        rest_y,
        "cancelled drag snaps to rest under reduced motion"
    );
    settle(&mut phys);
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    assert_eq!(phys.frame().y, rest_y);
}

#[test]
fn downward_pull_with_sharp_upward_snap_back_never_dismisses_island_toast() {
    // Pure single-source predicate boundary and non-finite checks.
    assert!(!should_dismiss_island_swipe(20.0, -800.0));
    assert!(!should_dismiss_island_swipe(0.0, -800.0));
    assert!(!should_dismiss_island_swipe(f32::NAN, -800.0));
    assert!(!should_dismiss_island_swipe(-40.0, f32::NEG_INFINITY));
    assert!(should_dismiss_island_swipe(-1.0, -SWIPE_DISMISS_VELOCITY_PT_S));
    assert!(should_dismiss_island_swipe(-SWIPE_DISMISS_DISTANCE_PT, 0.0));

    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);

    // Pull downward (+80 pt rubber-band), then flick sharply upward while still below rest
    // (dy = +20 pt > 0, vy << -420 pt/s): must NOT dismiss!
    phys.begin_drag(80.0, 0);
    phys.update_drag(80.0, 160.0, 16);
    phys.update_drag(50.0, 130.0, 32);
    phys.update_drag(20.0, 100.0, 48);
    assert!(
        !phys.end_drag(),
        "upward snap-back flick while still on downward rubber-band side must not dismiss"
    );
    assert_ne!(phys.phase(), IslandToastPhase::Collapsing);
    assert_ne!(phys.phase(), IslandToastPhase::Hidden);

    // Settle back to Open, then confirm true upward pull + flick DOES still dismiss.
    for _ in 0..180 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Open);

    phys.begin_drag(80.0, 1000);
    phys.update_drag(-10.0, 70.0, 1016);
    phys.update_drag(-20.0, 60.0, 1032);
    assert!(
        phys.end_drag(),
        "upward flick past rest (dy < 0, vy <= -420 pt/s) must dismiss"
    );
    assert_eq!(phys.phase(), IslandToastPhase::Collapsing);
}

#[test]
fn island_return_spring_settles_at_zero_delta_and_never_overshoots_top_edge() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);
    let rest_y = phys.frame().y;

    // 1. dy == 0.0 (tap or snap-back to rest) stays settled in Open with zero phantom excursion.
    for vy in [0.0_f32, -1200.0, 1200.0] {
        phys.begin_drag(80.0, 0);
        assert!(!phys.end_drag_with_velocity(0.0, vy, true));
        assert_eq!(
            phys.phase(),
            IslandToastPhase::Open,
            "dy=0 vy={vy} must remain Open without spawning spring loop"
        );
        assert!(!phys.is_animating());
        assert_eq!(phys.frame().y, rest_y);
    }

    // 2. Downward rubber-band pull with strong upward snap-back flick NEVER overshoots above
    //    `rest_y` across all common frame rates (30/60/120/240 Hz), and extreme downward outward
    //    flicks stay below the 200 pt rubber-band asymptote.
    for dt in [1.0_f32 / 30.0, 1.0 / 60.0, 1.0 / 120.0, 1.0 / 240.0] {
        for dy in [20.0_f32, 80.0, 200.0] {
            for vy in [-5000.0_f32, -1200.0, 0.0, 100_000.0] {
                let mut p = IslandToastPhysics::new();
                p.present(1, geom, false);
                p.begin_drag(80.0, 0);
                p.update_drag(dy, 80.0 + dy, 16);
                assert!(!p.end_drag_with_velocity(dy, vy, true));
                for step in 0..800 {
                    let drag_offset = p.frame().y - rest_y;
                    assert!(
                        drag_offset >= -1e-4,
                        "island return spring overshot above top edge: dt={dt} dy={dy} vy={vy} step={step} drag_offset={drag_offset}"
                    );
                    assert!(
                        drag_offset < 200.0,
                        "island outward flick exceeded 200pt asymptote: dt={dt} dy={dy} vy={vy} step={step} drag_offset={drag_offset}"
                    );
                    if !p.step(dt) {
                        break;
                    }
                }
                assert_eq!(p.phase(), IslandToastPhase::Open);
                assert!((p.frame().y - rest_y).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn island_reduced_motion_toggle_mid_spring_and_mid_expand_snaps_geometry_cleanly() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );

    // 1. Mid-drag-return spring: toggling ReducedMotion true snaps drag_y to 0 and settles Open.
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);
    let rest_y = phys.frame().y;
    phys.begin_drag(80.0, 0);
    phys.update_drag(80.0, 160.0, 16);
    assert!(!phys.end_drag_with_velocity(80.0, 0.0, true));
    assert!(phys.step(1.0 / 60.0));
    assert!(phys.frame().y > rest_y + 5.0);

    phys.set_reduced_motion(true);
    assert_eq!(phys.phase(), IslandToastPhase::Open);
    assert!(!phys.is_animating());
    assert!((phys.frame().y - rest_y).abs() < 1e-4);
    phys.set_reduced_motion(false);
    assert!((phys.frame().y - rest_y).abs() < 1e-4);

    // 2. Mid-expand morph: toggling ReducedMotion true snaps geometry immediately to expanded
    //    while allowing opacity cross-fade to settle cleanly to Open.
    let mut morph = IslandToastPhysics::new();
    morph.present(1, geom, true);
    for _ in 0..2 {
        assert!(morph.step(1.0 / 60.0));
    }
    assert!(morph.frame().width < geom.expanded.width - 5.0);
    morph.set_reduced_motion(true);
    assert!((morph.frame().width - geom.expanded.width).abs() < 1e-3);
    assert!((morph.frame().height - geom.expanded.height).abs() < 1e-3);
    assert!((morph.frame().y - geom.expanded.y).abs() < 1e-3);
    for _ in 0..90 {
        if !morph.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(morph.phase(), IslandToastPhase::Open);
    assert!((morph.frame().width - geom.expanded.width).abs() < 1e-3);
}

#[test]
fn island_mid_spring_regrab_preserves_visual_y_from_downward_and_upward_returns() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );

    // 1. Downward rubber-band spring return re-grab preserves exact visual y.
    let mut down = IslandToastPhysics::new();
    down.present(1, geom, false);
    let rest_y = down.frame().y;
    down.begin_drag(80.0, 0);
    down.update_drag(100.0, 180.0, 16);
    assert!(!down.end_drag_with_velocity(100.0, 0.0, true));
    for _ in 0..2 {
        assert!(down.step(1.0 / 60.0));
    }
    let mid_down = down.frame().y;
    assert!(mid_down > rest_y + 5.0);
    down.begin_drag(100.0, 100);
    assert!(
        (down.frame().y - mid_down).abs() < 1e-3,
        "downward mid-spring begin_drag jumped from {mid_down} to {}",
        down.frame().y
    );
    down.update_drag(0.0, 100.0, 116);
    assert!(
        (down.frame().y - mid_down).abs() < 1e-3,
        "downward mid-spring update_drag(0) jumped from {mid_down} to {}",
        down.frame().y
    );

    // 2. Upward sub-threshold spring return re-grab preserves exact visual y and chains dismiss.
    let mut up = IslandToastPhysics::new();
    up.present(1, geom, false);
    up.begin_drag(80.0, 0);
    up.update_drag(-16.0, 64.0, 200);
    assert!(!up.end_drag_with_velocity(-16.0, 0.0, true));
    assert!(up.step(1.0 / 60.0));
    let mid_up = up.frame().y;
    assert!(mid_up < rest_y - 2.0);
    up.begin_drag(64.0, 300);
    assert!(
        (up.frame().y - mid_up).abs() < 1e-3,
        "upward mid-spring begin_drag jumped from {mid_up} to {}",
        up.frame().y
    );
    up.update_drag(0.0, 64.0, 316);
    assert!((up.frame().y - mid_up).abs() < 1e-3);
    up.update_drag(-20.0, 44.0, 400);
    assert!(up.end_drag_with_velocity(-20.0, 0.0, true));
    assert_eq!(up.phase(), IslandToastPhase::Collapsing);
}

#[test]
fn island_downward_reversal_velocity_cancels_distance_dismissal() {
    assert!(should_dismiss_island_swipe(-25.0, 0.0));
    assert!(
        !should_dismiss_island_swipe(-25.0, 500.0),
        "sharp downward reversal velocity must cancel distance-based swipe-up dismissal"
    );
    assert!(!should_dismiss_island_swipe(-30.0, 180.0));

    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);
    phys.begin_drag(80.0, 0);
    phys.update_drag(-20.0, 60.0, 50);
    phys.update_drag(-40.0, 40.0, 100);
    phys.update_drag(-32.0, 48.0, 116);
    phys.update_drag(-25.0, 55.0, 132);
    assert!(
        !phys.end_drag(),
        "reversing sharply downward from -40 to -25 must cancel distance-based dismissal"
    );
    assert_ne!(phys.phase(), IslandToastPhase::Collapsing);

    // Direct event-clock velocity reversal vs zero-velocity distance dismissal.
    let mut direct = IslandToastPhysics::new();
    direct.present(2, geom, false);
    direct.begin_drag(80.0, 0);
    direct.update_drag(-25.0, 55.0, 16);
    assert!(!direct.end_drag_with_velocity(-25.0, 500.0, true));
    assert_ne!(direct.phase(), IslandToastPhase::Collapsing);
    direct.begin_drag(80.0, 100);
    assert!(direct.end_drag_with_velocity(-25.0, 0.0, true));
    assert_eq!(direct.phase(), IslandToastPhase::Collapsing);

    // Non-animated cancel (Headless) snaps immediately back to Open with drag_y == 0.0,
    // even when cancelling a drag started mid-expand morph.
    let mut headless = IslandToastPhysics::new();
    headless.present(1, geom, true);
    assert!(headless.step(1.0 / 60.0));
    headless.begin_drag(80.0, 0);
    headless.update_drag(80.0, 160.0, 16);
    headless.cancel_drag(false);
    assert_eq!(headless.phase(), IslandToastPhase::Open);
    assert!(!headless.is_animating());
    assert_eq!(headless.frame().y, geom.expanded.y);
    assert_eq!(headless.frame().width, geom.expanded.width);
    assert_eq!(headless.frame().opacity, 1.0);
}
