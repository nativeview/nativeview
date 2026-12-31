use super::*;
use crate::positioning::Placement;

#[test]
fn transform_origin_anchors_toward_trigger_and_flips_in_rtl() {
    assert_eq!(
        overlay_transform_origin(Placement::BottomStart, false),
        (0.0, 0.0)
    );
    assert_eq!(
        overlay_transform_origin(Placement::BottomStart, true),
        (1.0, 0.0)
    );
    assert_eq!(
        overlay_transform_origin(Placement::TopEnd, false),
        (1.0, 1.0)
    );
    assert_eq!(
        overlay_transform_origin(Placement::TopEnd, true),
        (0.0, 1.0)
    );
    assert_eq!(overlay_transform_origin(Placement::Left, false), (1.0, 0.5));
    assert_eq!(overlay_transform_origin(Placement::Left, true), (0.0, 0.5));
    assert_eq!(
        overlay_transform_origin(Placement::RightStart, false),
        (0.0, 0.0)
    );
    assert_eq!(
        overlay_transform_origin(Placement::RightStart, true),
        (1.0, 0.0)
    );
}

#[test]
fn mid_flight_reversal_is_continuous_for_cold_and_warm_instant_reentry() {
    for reopen_instant in [false, true] {
        let mut st = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD);
        assert!(
            st.set_open(true, false, true, 1_000.0) && st.phase() == OverlayMotionPhase::Entering
        );
        assert!(st.step(75.0));
        let before_exit = st.frame(Placement::BottomStart, false);
        assert!((before_exit.opacity - 0.875).abs() < 0.02);

        // Entering -> Exiting must be C0-continuous across opacity/scale/offset.
        assert!(
            st.set_open(false, false, true, 1_080.0) && st.phase() == OverlayMotionPhase::Exiting
        );
        let after_exit = st.frame(Placement::BottomStart, false);
        assert!((after_exit.opacity - before_exit.opacity).abs() < 1e-4);
        assert!((after_exit.scale - before_exit.scale).abs() < 1e-4);
        assert!((after_exit.translate_y - before_exit.translate_y).abs() < 1e-3);
        assert!(st.is_mounted());

        // Step down then reverse Exiting -> Entering (both instant=false and warm instant=true)
        // -> must reverse smoothly without snapping to 1.0!
        assert!(st.step(30.0));
        let before_enter = st.frame(Placement::BottomStart, false);
        assert!(before_enter.opacity < after_exit.opacity);
        assert!(
            st.set_open(true, reopen_instant, true, 1_120.0)
                && st.phase() == OverlayMotionPhase::Entering
        );
        let after_enter = st.frame(Placement::BottomStart, false);
        assert!((after_enter.opacity - before_enter.opacity).abs() < 1e-4);
        assert!((after_enter.scale - before_enter.scale).abs() < 1e-4);
        assert!((after_enter.translate_y - before_enter.translate_y).abs() < 1e-3);

        // Sustained rapid burst skips animation cleanly.
        let _ = st.set_open(false, false, true, 1_160.0);
        assert!(
            !st.set_open(true, false, true, 1_200.0)
                && st.phase() == OverlayMotionPhase::Open
                && st.progress() == 1.0
        );
    }
}

#[test]
fn warm_group_morph_glides_and_reverses_morph_exit_reopen_without_snap() {
    for reopen_instant in [false, true] {
        let mut st = OverlayMotionState::new(false, OverlayMotionConfig::TOOLTIP);
        assert!(st.set_open_with_morph(true, true, Some((-80.0, 0.0)), true, 200.0));
        let start = st.frame(Placement::Top, false);
        assert!(
            start.opacity == 1.0 && start.scale == 1.0 && (start.translate_x + 80.0).abs() < 1e-3
        );
        assert!(st.step(40.0));
        let mid_morph = st.frame(Placement::Top, false);
        assert!(mid_morph.translate_x > -80.0 && mid_morph.translate_x < 0.0);

        // Interrupt morph -> exit -> step -> reopen -> step through settled frame without snapping!
        assert!(st.set_open(false, false, true, 250.0));
        assert!((st.frame(Placement::Top, false).translate_x - mid_morph.translate_x).abs() < 1e-3);
        assert!(st.step(20.0));
        let before_reopen = st.frame(Placement::Top, false);
        assert!(st.set_open(true, reopen_instant, true, 280.0));
        let at_reopen = st.frame(Placement::Top, false);
        assert!((at_reopen.translate_x - before_reopen.translate_x).abs() < 1e-3);
        assert!((at_reopen.opacity - before_reopen.opacity).abs() < 1e-4);
        let mut prev_abs = at_reopen.translate_x.abs();
        while st.step(8.0) {
            let cur_abs = st.frame(Placement::Top, false).translate_x.abs();
            assert!(
                cur_abs <= prev_abs + 1e-3,
                "reopen offset must decay smoothly toward 0"
            );
            prev_abs = cur_abs;
        }
        assert!(prev_abs < 2.0 && st.frame(Placement::Top, false).translate_x == 0.0);
    }

    let mut rm = OverlayMotionState::new(false, OverlayMotionConfig::TOOLTIP);
    rm.set_reduced_motion(true);
    assert!(!rm.set_open_with_morph(true, true, Some((-80.0, 0.0)), true, 300.0));
    assert_eq!(rm.frame(Placement::Top, false).translate_x, 0.0);
}

#[test]
fn immediate_first_step_and_zero_step_morph_exit_reversal_preserves_frame() {
    for step_ms in [0.0f32, 0.001f32, 0.35f32] {
        let mut st = OverlayMotionState::new(false, OverlayMotionConfig::TOOLTIP);
        assert!(st.set_open_with_morph(true, true, Some((-80.0, 0.0)), true, 100.0));
        assert!(st.step(40.0));
        assert!(st.set_open(false, false, true, 150.0));
        if step_ms > 0.0 {
            assert!(st.step(step_ms));
        }
        let before = st.frame(Placement::Top, false);
        assert!(st.set_open(true, false, true, 160.0));
        let after = st.frame(Placement::Top, false);
        assert!((after.opacity - before.opacity).abs() < 1e-4);
        assert!((after.scale - before.scale).abs() < 1e-4);
        assert!((after.translate_x - before.translate_x).abs() < 1e-3);
        assert!((after.translate_y - before.translate_y).abs() < 1e-3);
        while st.step(8.0) {}
        let settled = st.frame(Placement::Top, false);
        assert_eq!(
            (
                settled.opacity,
                settled.scale,
                settled.translate_x,
                settled.translate_y
            ),
            (1.0, 1.0, 0.0, 0.0)
        );
    }
}

#[test]
fn reopening_to_exiting_to_zero_step_reopen_preserves_sampled_frame() {
    let mut cfg = OverlayMotionConfig::TOOLTIP;
    cfg.rapid_window_ms = 0.0;
    let mut st = OverlayMotionState::new(false, cfg);
    assert!(st.set_open_with_morph(true, true, Some((-80.0, 0.0)), true, 100.0));
    assert!(st.step(40.0));
    assert!(st.set_open(false, false, true, 200.0));
    assert!(st.step(25.0));
    assert!(st.set_open(true, false, true, 300.0));
    assert!(st.step(10.0));
    // Interrupt during Reopening while opacity & scale are strictly below 1.0!
    let before_exit2 = st.frame(Placement::Top, false);
    assert!(before_exit2.opacity < 0.99 && before_exit2.scale < 0.999);
    assert!(st.set_open(false, false, true, 400.0));
    let after_exit2 = st.frame(Placement::Top, false);
    assert!((after_exit2.opacity - before_exit2.opacity).abs() < 1e-4);
    assert!((after_exit2.scale - before_exit2.scale).abs() < 1e-4);
    assert!((after_exit2.translate_x - before_exit2.translate_x).abs() < 1e-3);
    // Immediately reopen with ZERO exit step elapsed -> must preserve exact sampled frame (< 1.0)!
    assert!(st.set_open(true, false, true, 500.0));
    let after_reopen2 = st.frame(Placement::Top, false);
    assert!((after_reopen2.opacity - after_exit2.opacity).abs() < 1e-4);
    assert!((after_reopen2.scale - after_exit2.scale).abs() < 1e-4);
    assert!((after_reopen2.translate_x - after_exit2.translate_x).abs() < 1e-3);
    while st.step(8.0) {}
    let settled = st.frame(Placement::Top, false);
    assert_eq!(
        (
            settled.opacity,
            settled.scale,
            settled.translate_x,
            settled.translate_y
        ),
        (1.0, 1.0, 0.0, 0.0)
    );
}

#[test]
fn reduced_motion_suppresses_scale_and_offset_and_snaps() {
    let mut st = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD);
    st.set_reduced_motion(true);
    assert!(!st.set_open(true, false, true, 500.0));
    let f = st.frame(Placement::BottomStart, false);
    assert_eq!(
        (
            f.scale,
            f.translate_x,
            f.translate_y,
            f.opacity,
            f.origin_x,
            f.origin_y
        ),
        (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    );
}
