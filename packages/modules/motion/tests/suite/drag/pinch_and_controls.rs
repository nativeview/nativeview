//! Regression tests for `PinchZoomController` (log-scale rubber band asymptotic cap, catch
//! without pan jump, simultaneous rotation centroid anchoring, overscale velocity slope damping,
//! config sanitization), `DragControls` / `DragHandleModifier` (handle-mounted-before-target axis
//! lock & target replacement release), `MotionPathLengthModifier` (zero leak on unmount), and
//! `f32::MAX` tick saturation under `time_scale > 1.0`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::FrameId;
use nativeview_gestures::GestureTable;
use nativeview_motion::{
    use_drag_controls, DragAxis, DragConfig, DragController, DragControls, MotionPreference,
    MotionValues, NodeMotionExt, PinchZoomConfig, PinchZoomController,
};
use nativeview_physics::EasingCurve;
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_view::{Node, ReactiveSurface, Show};

use super::settle;

#[test]
fn pinch_zoom_asymptotic_cap_simultaneous_rotation_and_config_sanitization() {
    let values = MotionValues::new();
    let scale = values.create(1.0);
    let rot = values.create(0.0);
    let (px, py) = (values.create(0.0), values.create(0.0));
    let cfg = PinchZoomConfig::new()
        .scale_bounds(1.5, 3.0)
        .max_scale(-1.0)
        .min_scale(f32::NAN)
        .elastic_log_range(0.4)
        .rotation_snap_deg(Some(90.0));
    // P2 #3: invalid .max_scale(-1.0) / .min_scale(NAN) must NOT clobber valid bounds.
    assert_eq!(cfg.min_scale_value(), 1.5);
    assert_eq!(cfg.max_scale_value(), 3.0);

    scale.set(1.5);
    let mut ctrl = PinchZoomController::new(cfg, scale, Some(rot))
        .with_pan(px, py)
        .anchor_origin(100.0, 100.0);

    // Zoom 2x (1.5 -> 3.0) around (150, 100): rel = (+50, 0), pan shifts by (-50, 0).
    ctrl.begin_pinch(150.0, 100.0);
    ctrl.update_pinch(2.0, 150.0, 100.0);
    assert!((scale.get() - 3.0).abs() < 1e-4);
    assert!((px.get() - (-50.0)).abs() < 1e-3, "px={}", px.get());
    assert!(py.get().abs() < 1e-3);

    // P2 #3: simultaneous 90-degree clockwise rotation rotates (+50, 0) to (0, +50) scaled by 2x
    // -> pan shifts to (50, -100) so the content point stays locked under focal (150, 100)!
    ctrl.begin_rotate(150.0, 100.0);
    ctrl.update_rotate(90.0_f32.to_radians(), 150.0, 100.0);
    assert!((rot.get() - 90.0).abs() < 1e-3);
    assert!((px.get() - 50.0).abs() < 1e-2, "rotated px={}", px.get());
    assert!((py.get() - (-100.0)).abs() < 1e-2, "rotated py={}", py.get());
    ctrl.release_rotate(0.0);

    // P1 #2: extreme overscale MUST saturate strictly below max_scale * exp(elastic_log_range)!
    let asymptote = 3.0 * 0.4_f32.exp();
    ctrl.update_pinch(1_000.0, 150.0, 100.0);
    assert!(
        scale.get() > 3.0 && scale.get() < asymptote,
        "rubber-band scale {} must saturate below asymptote {asymptote}",
        scale.get()
    );

    // Catching mid-overscale must NOT jump pan (origin_shown_scale is exact cur_scale).
    let pan_before_catch = (px.get(), py.get());
    ctrl.release_pinch(50.0);
    let _ = values.tick(1.0 / 120.0);
    // Velocity slope damping prevents huge outward fling past asymptote.
    assert!(scale.get() < asymptote, "damped release must stay under asymptote");
    ctrl.begin_pinch(150.0, 100.0);
    let pan_at_catch = (px.get(), py.get());
    ctrl.update_pinch(1.0, 150.0, 100.0);
    assert!((px.get() - pan_at_catch.0).abs() < 1e-3, "catch jumped px");
    assert!((py.get() - pan_at_catch.1).abs() < 1e-3, "catch jumped py");
    let _ = pan_before_catch;

    ctrl.release_pinch(0.5);
    settle(values);
    assert!((scale.get() - 3.0).abs() < 1e-3);
}

#[test]
fn pinch_zoom_reduced_motion_and_non_finite_rotation_snap_are_safe() {
    let values = MotionValues::new();
    values.set_preference(MotionPreference::Reduce);
    let scale = values.create(1.0);
    let rot = values.create(0.0);
    let mut ctrl = PinchZoomController::new(
        PinchZoomConfig::new()
            .scale_bounds(1.0, 2.0)
            .rotation_snap_deg(Some(90.0)),
        scale,
        Some(rot),
    );
    ctrl.begin_pinch(0.0, 0.0);
    ctrl.update_pinch(4.0, 0.0, 0.0);
    assert!(scale.get() > 2.0);
    ctrl.release_pinch(1.0);
    assert!((scale.get() - 2.0).abs() < 1e-4);
    assert!(!scale.is_animating());

    // Huge rotation value near f32::MAX must not produce NaN on snap.
    rot.set(f32::MAX);
    ctrl.begin_rotate(0.0, 0.0);
    ctrl.release_rotate(0.0);
    assert!(rot.get().is_finite());
}

#[test]
fn drag_handle_mounted_before_target_updates_axis_lock_and_rebind_releases_old_target() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let controls = use_drag_controls();
    let controls_for_view = controls.clone();
    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let show_cap = Rc::clone(&show_slot);

    // Mount handle BEFORE target exists; then mount target with DragAxis::Y.
    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        let show_target = Signal::new(false);
        *show_cap.borrow_mut() = Some(show_target);
        let c_handle = controls_for_view.clone();
        let c_target = controls_for_view.clone();
        Node::new()
            .child(Node::new().drag_handle(c_handle))
            .child(Show::new(show_target, move || {
                Node::new().drag_with_controls(
                    DragConfig::new().axis(DragAxis::Y).drag_listener(false),
                    x,
                    y,
                    c_target.clone(),
                )
            }))
    });
    let _ = surface.reconcile(FrameId(1));
    let show_target = show_slot.borrow().expect("show_target signal");
    let root_wrapper = surface.store().children(NodeId::ROOT)[0];
    let hid = surface.store().children(root_wrapper)[0];
    let flags_before = surface
        .store()
        .try_row::<GestureTable>(hid)
        .expect("handle gesture row")
        .flags();
    assert!(flags_before.contains(nativeview_gestures::GestureNodeFlags::HAS_PAN_X));
    assert!(flags_before.contains(nativeview_gestures::GestureNodeFlags::HAS_PAN_Y));

    // Now mount the DragAxis::Y target — handle's gesture row must update to vertical-only pan!
    surface.in_root_scope(|| show_target.set(true));
    let _ = surface.reconcile(FrameId(2));
    let flags_after = surface
        .store()
        .try_row::<GestureTable>(hid)
        .expect("handle gesture row after attach")
        .flags();
    assert!(
        !flags_after.contains(nativeview_gestures::GestureNodeFlags::HAS_PAN_X)
            && flags_after.contains(nativeview_gestures::GestureNodeFlags::HAS_PAN_Y),
        "handle mounted before target must adopt DragAxis::Y; flags={flags_after:?}"
    );

    // DragControls::for_axis sets axis upfront before attach, and re-attaching releases old drag.
    let pre = DragControls::for_axis(DragAxis::X);
    assert_eq!(pre.axis(), DragAxis::X);
    let t1 = Rc::new(RefCell::new(DragController::new(DragConfig::new().axis(DragAxis::X), x, y)));
    let (x2, y2) = (values.create(0.0), values.create(0.0));
    let t2 = Rc::new(RefCell::new(DragController::new(DragConfig::new().axis(DragAxis::Y), x2, y2)));
    pre.attach(&t1);
    pre.start();
    assert!(t1.borrow().is_dragging());
    pre.attach(&t2);
    assert!(!t1.borrow().is_dragging(), "replacing target must release in-flight drag on old target");
    assert_eq!(pre.axis(), DragAxis::Y);
}

#[test]
fn motion_path_length_disposes_derived_value_slot_on_unmount() {
    let values = MotionValues::new();
    let progress = values.create(0.0);
    let baseline = values.with_arena_ref(|a| a.ids().count());
    assert_eq!(baseline, 1);

    let shown_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let shown_cap = Rc::clone(&shown_slot);
    let mut surface = ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        let shown = Signal::new(true);
        *shown_cap.borrow_mut() = Some(shown);
        Node::new().child(Show::new(shown, move || {
            Node::new().motion_path_length(progress, 240.0)
        }))
    });
    let _ = surface.reconcile(FrameId(1));
    let shown = shown_slot.borrow().expect("shown signal");
    assert_eq!(values.with_arena_ref(|a| a.ids().count()), baseline + 1);

    // Unmount and re-mount multiple times: arena slot count must always return to baseline!
    for frame in 2..=6 {
        let next = frame % 2 == 1;
        surface.in_root_scope(|| shown.set(next));
        let _ = surface.reconcile(FrameId(frame));
        let expected = if next { baseline + 1 } else { baseline };
        assert_eq!(
            values.with_arena_ref(|a| a.ids().count()),
            expected,
            "motion_path_length leaked derived MotionValue slot on frame {frame}"
        );
    }
}

#[test]
fn tick_f32_max_with_time_scale_above_one_settles_cleanly() {
    let values = MotionValues::new();
    values.set_time_scale(2.0);
    let v = values.create(0.0);
    v.animate(nativeview_motion::value::with_timing(100.0, 200, EasingCurve::Linear));
    assert!(v.is_animating());
    let still = values.tick(f32::MAX);
    assert!(!still, "tick(f32::MAX) with time_scale=2.0 must settle instead of overflowing to INF");
    assert!((v.get() - 100.0).abs() < 1e-3);
}

#[test]
fn pinch_regrabs_use_logarithmic_bounds_and_the_configured_viewport_bit_for_bit() {
    use nativeview_motion::RubberBandSpec;
    let range = 0.4;
    let band = RubberBandSpec { min_viewport: range, ..RubberBandSpec::APPLE };
    let values = MotionValues::new();
    for elastic in [None, Some(RubberBandSpec::APPLE)] {
        for initial in [0.85_f32, 1.0, 1.5, 2.0, 2.3] {
            let scale = values.create(initial);
            let config = PinchZoomConfig::new().scale_bounds(1.0, 2.0).elastic(elastic).elastic_log_range(range);
            let mut pinch = PinchZoomController::new(config, scale, None);
            pinch.begin_pinch(0.0, 0.0);
            let shown = initial.ln();
            let edge = shown.clamp(0.0, 2.0_f32.ln());
            let start = elastic.map_or(shown, |_| edge + band.inverse(shown - edge, range));
            for factor in [0.5_f32, 1.0, 1.1, 3.0] {
                let raw = start + factor.ln();
                let bound = raw.clamp(0.0, 2.0_f32.ln());
                let expected = elastic.map_or(bound, |_| bound + band.forward(raw - bound, range));
                pinch.update_pinch(factor, 0.0, 0.0);
                assert_eq!(scale.get().to_bits(), expected.exp().to_bits());
            }
        }
    }
}
