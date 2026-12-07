//! Real CPU-Skia pixel verification of `packages/modules/motion/example` (`MotionDriver`).
//! Every pixel check crops strictly to the `motion-stage-frame` interior (never buttons/badges).
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::FrameId;
use nativeview_motion_showcase::create_showcase_surface;
use nativeview_motion_showcase::desktop::{
    create_headless_motion_backend, press_test_id, render_stage_interior, run_headless_smoke,
};
use nativeview_motion_showcase::state::{MotionPreset, StagePose};

#[test]
fn headless_smoke_verifies_mid_flight_interpolation_reduced_snap_and_idle_settle() {
    let report = run_headless_smoke().expect("headless smoke must succeed");
    assert_eq!(report.presets_verified, MotionPreset::ALL.len());
    assert!(report.mid_flight_distinct);
    assert!(report.reduced_motion_snapped);
    assert!(report.settled_idle);
}

#[test]
fn mid_flight_retargeting_converges_cleanly_to_new_target_and_idles() {
    let mut surface = create_showcase_surface();
    let (mut backend, mut cpu) = create_headless_motion_backend().expect("headless backend");
    let mut frame = FrameId(1);

    let rest = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("rest");
    frame = frame.next();

    // Start Resting -> Elevated under BouncySpring.
    press_test_id(&mut surface, MotionPreset::BouncySpring.test_id()).expect("bouncy");
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("preset");
    frame = frame.next();

    press_test_id(&mut surface, StagePose::Elevated.test_id()).expect("elevated");
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("start");
    frame = frame.next();

    assert!(backend.advance_animations(surface.store(), 0.08));
    let mid_elevated =
        render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("mid1");
    frame = frame.next();
    assert_ne!(
        mid_elevated, rest,
        "mid-flight spring pose must differ from resting stage pixels"
    );

    // Mid-flight retarget to Accent!
    press_test_id(&mut surface, StagePose::Accent.test_id()).expect("accent");
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("retarget");
    frame = frame.next();

    assert!(backend.advance_animations(surface.store(), 0.08));
    let mid_accent =
        render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("mid2");
    frame = frame.next();

    for _ in 0..120 {
        if !backend.advance_animations(surface.store(), 0.02) {
            break;
        }
    }
    assert!(
        !backend.needs_next_frame(),
        "retargeted spring must settle to idle with 0 active tracks"
    );
    let final_accent =
        render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("final");
    assert_ne!(mid_accent, final_accent, "mid-flight retarget must interpolate");
    assert_ne!(final_accent, rest, "final Accent pose must differ from Resting");
}

#[test]
fn reduced_motion_snaps_immediately_to_exact_settled_pixels() {
    // Compare full-motion settled Accent pixels against reduced-motion first-frame Accent pixels.
    let mut full_surface = create_showcase_surface();
    let (mut full_backend, mut full_cpu) =
        create_headless_motion_backend().expect("full backend");
    let _ = render_stage_interior(&mut full_surface, &mut full_backend, &mut full_cpu, FrameId(1))
        .expect("full rest");
    press_test_id(&mut full_surface, StagePose::Accent.test_id()).expect("full accent");
    let _ = render_stage_interior(&mut full_surface, &mut full_backend, &mut full_cpu, FrameId(2))
        .expect("full start");
    for _ in 0..120 {
        if !full_backend.advance_animations(full_surface.store(), 0.02) {
            break;
        }
    }
    let full_settled =
        render_stage_interior(&mut full_surface, &mut full_backend, &mut full_cpu, FrameId(3))
            .expect("full settled");

    let mut reduced_surface = create_showcase_surface();
    let (mut reduced_backend, mut reduced_cpu) =
        create_headless_motion_backend().expect("reduced backend");
    reduced_backend.set_reduce_animations(reduced_surface.store(), true);
    let _ = render_stage_interior(
        &mut reduced_surface,
        &mut reduced_backend,
        &mut reduced_cpu,
        FrameId(1),
    )
    .expect("reduced rest");
    press_test_id(&mut reduced_surface, StagePose::Accent.test_id()).expect("reduced accent");
    let reduced_immediate = render_stage_interior(
        &mut reduced_surface,
        &mut reduced_backend,
        &mut reduced_cpu,
        FrameId(2),
    )
    .expect("reduced immediate");

    assert!(!reduced_backend.needs_next_frame());
    assert_eq!(
        reduced_immediate, full_settled,
        "reduced-motion snap must match settled full-motion stage pixels identically"
    );
}
