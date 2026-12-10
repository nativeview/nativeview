//! Real CPU-Skia pixel verification of `packages/modules/motion/example` (`MotionDriver`).
//! Every pixel check crops strictly to the `motion-stage-frame` interior (never buttons/badges).
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::FrameId;
use nativeview_motion::MotionValues;
use nativeview_motion_showcase::create_showcase_surface;
use nativeview_motion_showcase::desktop::{
    create_headless_motion_backend, press_test_id, render_stage_interior, render_test_id_interior,
    run_headless_smoke,
};
use nativeview_motion_showcase::state::{MotionPreset, StagePose};

#[test]
fn headless_smoke_verifies_mid_flight_interpolation_reduced_snap_and_idle_settle() {
    let report = run_headless_smoke().expect("headless smoke must succeed");
    assert_eq!(report.presets_verified, MotionPreset::ALL.len());
    assert!(report.mid_flight_distinct);
    assert!(report.reduced_motion_snapped);
    assert!(report.settled_idle);
    assert!(report.motion_values_settled);
}

#[test]
fn mid_flight_retargeting_converges_cleanly_to_new_target_and_idles() {
    let values = MotionValues::new();
    let mut surface = create_showcase_surface(values);
    let (mut backend, mut cpu) = create_headless_motion_backend(values).expect("headless backend");
    let mut frame = FrameId(1);
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame).expect("mount");
    frame = frame.next();
    // Stop the infinite keyframe tiles so the stage alone decides when frames go idle.
    press_test_id(&mut surface, "kf-toggle-play").expect("stop keyframes");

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
    let full_values = MotionValues::new();
    let mut full_surface = create_showcase_surface(full_values);
    let (mut full_backend, mut full_cpu) =
        create_headless_motion_backend(full_values).expect("full backend");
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

    let reduced_values = MotionValues::new();
    let mut reduced_surface = create_showcase_surface(reduced_values);
    let (mut reduced_backend, mut reduced_cpu) =
        create_headless_motion_backend(reduced_values).expect("reduced backend");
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

#[test]
fn keyframe_presets_play_custom_pauses_and_mount_entry_starts_invisible() {
    let values = MotionValues::new();
    let mut surface = create_showcase_surface(values);
    let (mut backend, mut cpu) = create_headless_motion_backend(values).expect("headless backend");
    let mut frame = FrameId(1);
    let mut render = |surface: &mut _, backend: &mut _, id: &str, frame: &mut FrameId| {
        let out = render_test_id_interior(surface, backend, &mut cpu, *frame, id).expect(id);
        *frame = frame.next();
        out
    };

    // tw!("animate-*") presets move on their own: every tile changes between two instants.
    let tiles = ["kf-spin", "kf-pulse", "kf-bounce", "kf-ping", "kf-custom"];
    let before: Vec<_> = tiles.iter().map(|id| render(&mut surface, &mut backend, id, &mut frame)).collect();
    assert!(backend.needs_next_frame(), "infinite presets keep the display link running");
    // 10 frames: spin at 60deg (a quarter turn would look identical for a rounded square).
    for _ in 0..10 {
        assert!(backend.advance_animations(surface.store(), 1.0 / 60.0));
    }
    for (id, prev) in tiles.iter().zip(&before) {
        let now = render(&mut surface, &mut backend, id, &mut frame);
        assert_ne!(&now, prev, "{id} must animate");
    }

    // Pausing the custom keyframes (reactive `.animate(...)`) freezes its pixels.
    press_test_id(&mut surface, "kf-toggle-pause").expect("pause");
    let paused = render(&mut surface, &mut backend, "kf-custom", &mut frame);
    for _ in 0..15 {
        let _ = backend.advance_animations(surface.store(), 1.0 / 60.0);
    }
    assert_eq!(render(&mut surface, &mut backend, "kf-custom", &mut frame), paused, "paused pose held");

    // Mounting the entry card: its first frame is the invisible `starting:opacity-0` pose.
    let empty = render(&mut surface, &mut backend, "kf-entry-slot", &mut frame);
    press_test_id(&mut surface, "kf-mount").expect("mount");
    let first = render(&mut surface, &mut backend, "kf-entry-slot", &mut frame);
    assert_eq!(first, empty, "frame 0 shows the starting pose (opacity 0): no flash");
    for _ in 0..8 {
        let _ = backend.advance_animations(surface.store(), 1.0 / 60.0);
    }
    let mid = render(&mut surface, &mut backend, "kf-entry-slot", &mut frame);
    assert_ne!(mid, empty, "the card fades and scales in");
    for _ in 0..30 {
        let _ = backend.advance_animations(surface.store(), 1.0 / 60.0);
    }
    let settled = render(&mut surface, &mut backend, "kf-entry-slot", &mut frame);
    assert_ne!(settled, mid, "the entry transition finishes at the authored pose");
}


#[path = "skia/showcase.rs"]
mod showcase;
