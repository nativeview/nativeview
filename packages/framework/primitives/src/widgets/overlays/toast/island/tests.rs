use super::*;

#[test]
fn resolves_dynamic_island_notch_punch_hole_and_none() {
    let di = DisplayCutout::dynamic_island(393.0);
    let di_geom = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 340.0, 56.0);
    assert_eq!(di_geom.anchor, IslandToastAnchor::DynamicIsland);
    assert_eq!(di_geom.collapsed.width, 126.0);
    assert_eq!(di_geom.collapsed.height, 37.0);
    assert_eq!(di_geom.expanded.y, di_geom.collapsed.y);
    assert!(di_geom.content_top_inset >= 37.0);

    let notch = DisplayCutout::macbook_notch(1280.0);
    let notch_geom = resolve_island_geometry(notch, SafeAreaInsets::new(37.0, 0.0, 0.0, 0.0), 1280.0, 340.0, 56.0);
    assert_eq!(notch_geom.anchor, IslandToastAnchor::TopNotch);
    assert!(notch_geom.expanded.y >= 37.0 + CUTOUT_AVOIDANCE_MARGIN_PT);

    let ph = DisplayCutout::android_punch_hole(412.0);
    let ph_geom = resolve_island_geometry(ph, SafeAreaInsets::new(24.0, 0.0, 0.0, 0.0), 412.0, 340.0, 56.0);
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

    let none_geom = resolve_island_geometry(DisplayCutout::NONE, SafeAreaInsets::ZERO, 1280.0, 340.0, 56.0);
    assert_eq!(none_geom.anchor, IslandToastAnchor::FloatingTopCenter);
    assert!((none_geom.expanded.x - (1280.0 - 340.0) * 0.5).abs() < 0.01);
}

#[test]
fn spring_morph_mid_flight_retargeting_and_swipe_up_dismiss() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom1 = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 320.0, 52.0);
    let geom2 = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 356.0, 82.0);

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
    let geom = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 340.0, 60.0);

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
    assert_eq!(phys.frame().width, geom.expanded.width, "reduced motion must not shrink geometry");
    for _ in 0..90 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(phys.phase(), IslandToastPhase::Hidden);
}
