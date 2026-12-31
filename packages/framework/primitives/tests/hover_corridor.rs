//! Comprehensive TDD test suite for `HoverCorridor` and `point_in_buffered_safe_polygon`.
//!
//! Covers all 16 edge cases: all 4 sides, RTL, viewport collision flips, 5-point buffered polygon,
//! positive/zero/negative gaps, unmeasured/degenerate/NaN rects, directional intent, mouse/pen
//! micro-movement slop, monotone funnel fast-flicks, dwell timeout + reset, click priority,
//! touch bypass, multi-pointer isolation, keyboard preemption, and multi-level descendant rects.

use nativeview_abi::{NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::hover_corridor::{
    CorridorConfig, CorridorDecision, HoverCorridor, PointerSample,
};
use nativeview_primitives::positioning::{point_in_buffered_safe_polygon, Point, Rect};

const SUBMENU_RIGHT: Rect = Rect::new(200.0, 100.0, 180.0, 200.0);
const TRIGGER_LEFT: Rect = Rect::new(40.0, 100.0, 150.0, 32.0);

fn ms(v: u64) -> u64 {
    v * 1_000
}

#[test]
fn diagonal_crossing_toward_right_submenu_holds_and_enters_target() {
    let mut corridor = HoverCorridor::new(CorridorConfig::default());
    // Pointer leaves Export (y=116) heading diagonally toward PDF (y=260) in submenu on right.
    assert!(corridor.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));

    // Crosses sibling "Share" (y=155) while moving toward submenu -> Hold + reset dwell.
    let d1 = corridor.on_pointer_move(
        PointerSample::mouse(170.0, 155.0, ms(20)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
        &[],
    );
    assert_eq!(
        d1,
        CorridorDecision::Hold {
            dwell_ms: 140,
            reset_dwell: true,
        }
    );

    // Crosses "Move to..." (y=190) still inside triangle -> Hold + reset dwell.
    let d2 = corridor.on_pointer_move(
        PointerSample::mouse(190.0, 190.0, ms(40)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
        &[],
    );
    assert_eq!(
        d2,
        CorridorDecision::Hold {
            dwell_ms: 140,
            reset_dwell: true,
        }
    );

    // Enters submenu rect -> InsideTarget & corridor clears.
    let d3 = corridor.on_pointer_move(
        PointerSample::mouse(215.0, 220.0, ms(60)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
        &[],
    );
    assert_eq!(d3, CorridorDecision::InsideTarget);
    assert!(!corridor.is_active());
}

#[test]
fn moving_straight_down_leaves_triangle_and_commits_immediately() {
    let mut corridor = HoverCorridor::new(CorridorConfig::default());
    assert!(corridor.arm(
        PointerSample::mouse(120.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));

    // Straight down onto Share -> outside corridor -> CommitNow (0ms delay).
    let d = corridor.on_pointer_move(
        PointerSample::mouse(120.0, 152.0, ms(16)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
        &[],
    );
    assert_eq!(d, CorridorDecision::CommitNow);
    assert!(!corridor.is_active());
}

#[test]
fn all_four_sides_rtl_and_viewport_collision_flip() {
    // 1. Left side (RTL or viewport-right collision flip)
    let submenu_left = Rect::new(20.0, 100.0, 180.0, 200.0);
    let trigger_right = Rect::new(210.0, 100.0, 150.0, 32.0);
    let mut c_left = HoverCorridor::new(CorridorConfig::default());
    assert!(c_left.arm(
        PointerSample::mouse(240.0, 116.0, ms(0)),
        Some(trigger_right),
        Some(submenu_left),
    ));
    // Diagonal left-down toward submenu_left -> Hold.
    assert!(matches!(
        c_left.on_pointer_move(
            PointerSample::mouse(215.0, 160.0, ms(16)),
            Some(trigger_right),
            Some(submenu_left),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: true,
            ..
        }
    ));
    // Moving right (away from left-flipped submenu) -> CommitNow.
    assert_eq!(
        c_left.on_pointer_move(
            PointerSample::mouse(230.0, 160.0, ms(32)),
            Some(trigger_right),
            Some(submenu_left),
            &[],
        ),
        CorridorDecision::CommitNow
    );

    // 2. Bottom side (HoverCard / NavigationMenu opening below trigger)
    let card_bottom = Rect::new(100.0, 80.0, 300.0, 160.0);
    let trigger_top = Rect::new(180.0, 30.0, 80.0, 32.0);
    let mut c_bottom = HoverCorridor::new(CorridorConfig::default());
    assert!(c_bottom.arm(
        PointerSample::mouse(220.0, 62.0, ms(0)),
        Some(trigger_top),
        Some(card_bottom),
    ));
    assert!(matches!(
        c_bottom.on_pointer_move(
            PointerSample::mouse(160.0, 72.0, ms(16)),
            Some(trigger_top),
            Some(card_bottom),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: true,
            ..
        }
    ));

    // 3. Top side (HoverCard / Tooltip flipped above trigger)
    let card_top = Rect::new(100.0, 40.0, 300.0, 120.0);
    let trigger_bottom = Rect::new(200.0, 180.0, 80.0, 32.0);
    let mut c_top = HoverCorridor::new(CorridorConfig::default());
    assert!(c_top.arm(
        PointerSample::mouse(240.0, 180.0, ms(0)),
        Some(trigger_bottom),
        Some(card_top),
    ));
    assert!(matches!(
        c_top.on_pointer_move(
            PointerSample::mouse(180.0, 168.0, ms(16)),
            Some(trigger_bottom),
            Some(card_top),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: true,
            ..
        }
    ));
}

#[test]
fn buffered_five_point_polygon_tolerates_edge_grazing_near_apex() {
    let target = Rect::new(200.0, 100.0, 160.0, 100.0);
    let anchor = Point::new(150.0, 100.0); // aligned with top edge of target
    // Grazing 1.5px above the top edge near the apex would fail a razor-thin 3-point triangle,
    // but passes with a 2.0px buffer.
    assert!(point_in_buffered_safe_polygon(
        Point::new(155.0, 98.5),
        anchor,
        target,
        2.0
    ));
    // Far above the edge still fails.
    assert!(!point_in_buffered_safe_polygon(
        Point::new(155.0, 85.0),
        anchor,
        target,
        2.0
    ));
}

#[test]
fn positive_zero_and_negative_gap_rects_behave_cleanly() {
    // Zero gap: submenu touches trigger edge directly.
    let trig = Rect::new(40.0, 100.0, 160.0, 32.0);
    let sub_zero = Rect::new(200.0, 100.0, 160.0, 180.0);
    let mut c = HoverCorridor::new(CorridorConfig::default());
    assert!(c.arm(
        PointerSample::mouse(180.0, 116.0, ms(0)),
        Some(trig),
        Some(sub_zero),
    ));
    assert!(matches!(
        c.on_pointer_move(
            PointerSample::mouse(195.0, 145.0, ms(16)),
            Some(trig),
            Some(sub_zero),
            &[],
        ),
        CorridorDecision::Hold { .. }
    ));

    // Negative gap (overlapping rects by 8px).
    let sub_overlap = Rect::new(192.0, 100.0, 160.0, 180.0);
    let mut c_neg = HoverCorridor::new(CorridorConfig::default());
    assert!(c_neg.arm(
        PointerSample::mouse(170.0, 116.0, ms(0)),
        Some(trig),
        Some(sub_overlap),
    ));
    assert_eq!(
        c_neg.on_pointer_move(
            PointerSample::mouse(195.0, 120.0, ms(16)),
            Some(trig),
            Some(sub_overlap),
            &[],
        ),
        CorridorDecision::InsideTarget
    );
}

#[test]
fn unmeasured_degenerate_and_nan_rects_fail_safely() {
    let mut c = HoverCorridor::new(CorridorConfig::default());
    // Unmeasured initial frame (target_rect = None): arms in dwell-only fallback.
    assert!(c.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        None,
    ));
    assert!(matches!(
        c.on_pointer_move(
            PointerSample::mouse(160.0, 125.0, ms(50)),
            Some(TRIGGER_LEFT),
            None,
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: false,
            ..
        }
    ));
    // Once dwell elapses without a rect, commits cleanly.
    assert_eq!(
        c.on_dwell_timeout(ms(150)),
        CorridorDecision::CommitNow
    );

    // Non-finite cursor is rejected safely.
    assert!(!point_in_buffered_safe_polygon(
        Point::new(f32::NAN, 100.0),
        Point::new(150.0, 100.0),
        SUBMENU_RIGHT,
        2.0
    ));
    // Zero-area target rect does not divide by zero or trap, and never passes polygon test.
    let zero_rect = Rect::new(200.0, 100.0, 0.0, 0.0);
    assert!(!point_in_buffered_safe_polygon(
        Point::new(200.0, 100.0),
        Point::new(150.0, 100.0),
        zero_rect,
        2.0
    ));
    let mut c_zero = HoverCorridor::new(CorridorConfig::default());
    assert!(c_zero.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(zero_rect),
    ));
    assert_eq!(c_zero.on_dwell_timeout(ms(200)), CorridorDecision::CommitNow);

    // Zero-gap anchor 1px outside target (inside 2px buffer) must still allow diagonal travel!
    assert!(point_in_buffered_safe_polygon(
        Point::new(199.5, 160.0),
        Point::new(199.0, 116.0),
        SUBMENU_RIGHT,
        2.0
    ));
}

#[test]
fn dwell_timeout_commits_when_pausing_inside_triangle() {
    let mut c = HoverCorridor::new(CorridorConfig::default());
    assert!(c.arm(
        PointerSample::mouse(140.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    // Move partway into triangle over Share at t=20ms -> advances & resets dwell.
    assert_eq!(
        c.on_pointer_move(
            PointerSample::mouse(165.0, 145.0, ms(20)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            dwell_ms: 140,
            reset_dwell: true,
        }
    );
    // Tiny jitter while paused at t=80ms -> does NOT reset dwell.
    assert!(matches!(
        c.on_pointer_move(
            PointerSample::mouse(165.5, 145.5, ms(80)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: false,
            ..
        }
    ));
    // Dwell timer fires at t=160ms (>= 20 + 140) -> CommitNow!
    assert_eq!(c.on_dwell_timeout(ms(160)), CorridorDecision::CommitNow);
    assert!(!c.is_active());
}

#[test]
fn micro_movement_jitter_deadzone_for_mouse_and_pen() {
    // Mouse slop = 2px: 1.2px backward jitter does NOT cancel corridor.
    let mut c_mouse = HoverCorridor::new(CorridorConfig::default());
    assert!(c_mouse.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    assert!(matches!(
        c_mouse.on_pointer_move(
            PointerSample::mouse(148.8, 116.0, ms(10)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: false,
            ..
        }
    ));
    // Backward move of 6px exceeds mouse slop -> CommitNow.
    assert_eq!(
        c_mouse.on_pointer_move(
            PointerSample::mouse(144.0, 116.0, ms(20)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::CommitNow
    );

    // Pen slop = 4px: 3.2px backward jitter is absorbed.
    let mut c_pen = HoverCorridor::new(CorridorConfig::default());
    assert!(c_pen.arm(
        PointerSample::pen(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    assert!(matches!(
        c_pen.on_pointer_move(
            PointerSample::pen(146.8, 116.0, ms(10)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: false,
            ..
        }
    ));
}

#[test]
fn click_and_keyboard_preempt_corridor_immediately() {
    let mut c = HoverCorridor::new(CorridorConfig::default());
    assert!(c.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    // Clicking Share inside triangle immediately commits.
    assert_eq!(c.on_pointer_down(1), CorridorDecision::CommitNow);
    assert!(!c.is_active());

    // Keyboard navigation immediately cancels corridor.
    assert!(c.arm(
        PointerSample::mouse(150.0, 116.0, ms(100)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    assert_eq!(c.on_key_down(), CorridorDecision::CommitNow);
    assert!(!c.is_active());
}

#[test]
fn touch_bypasses_corridor_and_multi_pointer_is_isolated() {
    let mut c = HoverCorridor::new(CorridorConfig::default());
    // Touch never arms the corridor.
    assert!(!c.arm(
        PointerSample::touch(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    assert!(!c.is_active());

    // Arm with mouse pointer_id=1.
    assert!(c.arm(
        PointerSample {
            pos: Point::new(150.0, 116.0),
            pointer_id: nativeview_layout::overlay::CorridorPointerId(1),
            pointer_type: NV_POINTER_TYPE_MOUSE,
            timestamp_us: nativeview_abi::TimestampUs(ms(0)),
        },
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    // Stray movement from pointer_id=2 far outside does NOT cancel pointer 1's corridor.
    assert!(matches!(
        c.on_pointer_move(
            PointerSample {
                pos: Point::new(10.0, 10.0),
                pointer_id: nativeview_layout::overlay::CorridorPointerId(2),
                pointer_type: NV_POINTER_TYPE_PEN,
                timestamp_us: nativeview_abi::TimestampUs(ms(10)),
            },
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            reset_dwell: false,
            ..
        }
    ));
    assert!(c.is_active());

    // Touch event immediately cancels any active corridor.
    assert_eq!(
        c.on_pointer_move(
            PointerSample {
                pos: Point::new(170.0, 140.0),
                pointer_id: nativeview_layout::overlay::CorridorPointerId(3),
                pointer_type: NV_POINTER_TYPE_TOUCH,
                timestamp_us: nativeview_abi::TimestampUs(ms(20)),
            },
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::CommitNow
    );
}

#[test]
fn multi_level_nested_descendant_rect_keeps_ancestor_open() {
    let level2 = Rect::new(380.0, 140.0, 160.0, 160.0);
    let mut c = HoverCorridor::new(CorridorConfig::default());
    assert!(c.arm(
        PointerSample::mouse(150.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    // Fast flick straight into a level-2 descendant submenu clears corridor as InsideTarget.
    assert_eq!(
        c.on_pointer_move(
            PointerSample::mouse(410.0, 180.0, ms(16)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[level2],
        ),
        CorridorDecision::InsideTarget
    );
    assert!(!c.is_active());
}

#[test]
fn fast_flick_with_dropped_frames_stays_inside_monotone_funnel() {
    let mut c = HoverCorridor::new(CorridorConfig::default());
    assert!(c.arm(
        PointerSample::mouse(130.0, 116.0, ms(0)),
        Some(TRIGGER_LEFT),
        Some(SUBMENU_RIGHT),
    ));
    // Single large jump across 3 sibling rows toward bottom of submenu (dropped frames).
    assert_eq!(
        c.on_pointer_move(
            PointerSample::mouse(195.0, 260.0, ms(16)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::Hold {
            dwell_ms: 140,
            reset_dwell: true,
        }
    );
    // Next frame lands inside submenu.
    assert_eq!(
        c.on_pointer_move(
            PointerSample::mouse(210.0, 275.0, ms(32)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            &[],
        ),
        CorridorDecision::InsideTarget
    );
}

#[test]
fn disposed_corridor_controller_never_panics_on_any_method() {
    use nativeview_primitives::hover_corridor::HoverCorridorController;
    use nativeview_reactive::{
        Callback, ReactiveRuntime, create_child_scope, current_scope_id, dispose_scope, in_scope,
    };

    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let child = create_child_scope(current_scope_id()).expect("child scope");
        let (controller, noop) = in_scope(child, || {
            (
                HoverCorridorController::new(CorridorConfig::default()),
                Callback::new(|()| {}),
            )
        });
        assert!(controller.arm(
            PointerSample::mouse(150.0, 116.0, ms(0)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            noop,
        ));
        assert!(controller.is_active());

        // Dispose the owning scope, then exercise every controller accessor.
        dispose_scope(child);

        assert!(!controller.is_active());
        controller.cancel();
        assert!(!controller.arm(
            PointerSample::mouse(150.0, 116.0, ms(10)),
            Some(TRIGGER_LEFT),
            Some(SUBMENU_RIGHT),
            noop,
        ));
        assert_eq!(
            controller.on_pointer_move(
                PointerSample::mouse(170.0, 155.0, ms(20)),
                Some(TRIGGER_LEFT),
                Some(SUBMENU_RIGHT),
                &[],
                noop,
            ),
            CorridorDecision::Inactive
        );
        assert_eq!(controller.on_pointer_down(1), CorridorDecision::Inactive);
        assert_eq!(controller.on_key_down(), CorridorDecision::Inactive);
    });
}
