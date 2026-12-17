//! Slice 2B integration tests for [`DeclarativeMotionTickHook`] host compositor animation offload:
//! `caps == 0` parity, infinite `@keyframes` -> `TickDemand::Idle`, finite transitions/springs ->
//! `TickDemand::AfterMs`, generation bumps on retarget, `MotionPreference::Reduce`, partial caps
//! fallback, and zero-allocation steady-state publishing.

use super::common::{make_runtime, read_prop, submit_delta};
use nativeview_abi::{
    ColorRgba, NvAnimKeyframe, NvCompositorAnimation, NV_COMP_ANIM_CAP_ALL,
    NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY, NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM,
    NV_COMP_ANIM_CAP_TRANSITION_SPRING, NV_COMP_ANIM_CAP_TRANSITION_TIMED,
    NV_COMP_ANIM_EASING_EASE_OUT, NV_COMP_ANIM_EASING_LINEAR, NV_COMP_ANIM_KIND_KEYFRAME,
    NV_COMP_ANIM_KIND_SPRING, NV_COMP_ANIM_KIND_TIMED, NV_COMP_ANIM_PLAY_PAUSED,
    NV_COMP_ANIM_PLAY_RUNNING, NV_COMP_ANIM_PROP_OPACITY, NV_COMP_ANIM_PROP_ROTATE_DEG,
    NV_COMP_ANIM_PROP_TRANSLATE_X,
};
use nativeview_motion::{
    write_animations, write_transitions, AnimationFillMode, AnimationPlayState, AnimationSpec,
    DeclarativeMotionTickHook, EasingCurve, KeyframeStep, ReducedMotionBehavior, SpringSpec,
    TransitionProperty, TransitionSpec,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Transform, Typography, Visual};
use nv_runtime::{SurfaceRuntime, TickDemand, TickPriority};

struct Harness {
    now_ms: u64,
    rt: SurfaceRuntime,
    src: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Harness {
    fn new(caps: u32) -> Self {
        let mut rt = make_runtime();
        if caps != 0 {
            rt.set_compositor_anim_caps(caps).expect("set caps");
        }
        let hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        let (_id, waker) = rt
            .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
            .expect("add hook");
        handle.bind_waker(waker);
        Self {
            now_ms: 0,
            rt,
            src: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit(&mut self, f: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> NodeId) -> NodeId {
        let id = {
            let mut tx = self.src.tx();
            let id = f(&mut tx);
            tx.commit_into(&mut self.changes);
            id
        };
        submit_delta(&self.src, &self.changes, &mut self.enc, &mut self.buf, &mut self.rt);
        id
    }

    fn tick(&mut self, dt_ms: u64) -> nv_runtime::TickOutcome {
        self.now_ms += dt_ms;
        self.rt.tick_ex(dt_ms as f32 / 1000.0, self.now_ms).expect("tick")
    }

    fn compositor_anims(&self) -> (Vec<NvCompositorAnimation>, Vec<NvAnimKeyframe>) {
        let guard = self.rt.acquire_scene().expect("acquire");
        let view = guard.view();
        let anims = if view.compositor_animations.is_null() || view.compositor_animation_count == 0 {
            Vec::new()
        } else {
            // SAFETY: Borrowed slice is valid for `guard`.
            unsafe {
                core::slice::from_raw_parts(
                    view.compositor_animations,
                    view.compositor_animation_count as usize,
                )
            }
            .to_vec()
        };
        let kfs = if view.anim_keyframes.is_null() || view.anim_keyframe_count == 0 {
            Vec::new()
        } else {
            // SAFETY: Borrowed slice is valid for `guard`.
            unsafe {
                core::slice::from_raw_parts(view.anim_keyframes, view.anim_keyframe_count as usize)
            }
            .to_vec()
        };
        (anims, kfs)
    }

    fn read<V: nativeview_store::ScalarField>(
        &self,
        node: NodeId,
        field: nativeview_store::Prop<impl nativeview_store::NvTable, V>,
    ) -> Option<V> {
        let guard = self.rt.acquire_scene().expect("acquire");
        read_prop(guard.view(), node, field)
    }
}

fn boxed(tx: &mut nativeview_store::Transaction<'_>) -> NodeId {
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Layout>(n).width(Length::points(120.0)).height(Length::points(80.0));
    n
}

#[test]
fn caps_zero_keeps_infinite_keyframes_on_cpu_next_frame() {
    let mut h = Harness::new(0);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        n
    });
    let o = h.tick(100);
    assert_eq!(o.demand, TickDemand::NextFrame);
    let (anims, kfs) = h.compositor_anims();
    assert!(anims.is_empty(), "caps == 0 must emit no compositor animations");
    assert!(kfs.is_empty());
    let rot = h.read(node, Transform::ROTATE_DEG).expect("CPU override published");
    assert!((rot - 36.0).abs() < 1e-1, "CPU rotation should advance, got {rot}");
}

#[test]
fn infinite_keyframes_offloaded_returns_idle_and_emits_compositor_animation() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        n
    });
    let o = h.tick(16);
    assert_eq!(o.demand, TickDemand::Idle, "infinite offloaded @keyframes must sleep at 0Hz");

    let (anims, kfs) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    let a = anims[0];
    assert_eq!(a.node_id, node);
    assert_eq!(a.kind, NV_COMP_ANIM_KIND_KEYFRAME);
    assert_eq!(a.property, NV_COMP_ANIM_PROP_ROTATE_DEG);
    assert_eq!(a.play_state, NV_COMP_ANIM_PLAY_RUNNING);
    assert_eq!(a.easing_kind, NV_COMP_ANIM_EASING_LINEAR);
    assert!((a.duration_ms - 1000.0).abs() < 1e-3);
    assert_eq!(a.iterations, 0.0, "0.0 encodes infinite iterations");
    assert_eq!(a.keyframe_count, 2);
    let stops = &kfs[a.keyframe_offset as usize..(a.keyframe_offset + a.keyframe_count) as usize];
    assert_eq!(stops[0].offset, 0.0);
    assert_eq!(stops[0].value_f32, 0.0);
    assert_eq!(stops[1].offset, 1.0);
    assert_eq!(stops[1].value_f32, 360.0);

    // CPU override must be skipped for the offloaded transform channel.
    let authored_rot = h.read(node, Transform::ROTATE_DEG).unwrap_or(0.0);
    assert_eq!(authored_rot, 0.0, "offloaded track must not publish CPU override");

    // Pausing emits `PAUSED` with bumped generation and stays Idle.
    let prev_gen = a.generation;
    h.commit(|tx| {
        write_animations(tx, node, &[AnimationSpec::spin().play_state(AnimationPlayState::Paused)]);
        node
    });
    let o = h.tick(16);
    assert_eq!(o.demand, TickDemand::Idle);
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    assert_eq!(anims[0].play_state, NV_COMP_ANIM_PLAY_PAUSED);
    assert_ne!(anims[0].generation, prev_gen);

    // Removing the animation clears compositor_animations.
    h.commit(|tx| {
        write_animations(tx, node, &[]);
        node
    });
    let _ = h.tick(16);
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty());
}

#[test]
fn finite_timed_transition_returns_after_ms_and_settles_on_single_wakeup() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_TIMED);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(
            tx,
            n,
            &[TransitionSpec::new(TransitionProperty::Opacity, 300).easing(EasingCurve::EaseOut)],
        );
        n
    });
    let _ = h.tick(16);

    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(0.2);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    let a = anims[0];
    assert_eq!(a.node_id, node);
    assert_eq!(a.kind, NV_COMP_ANIM_KIND_TIMED);
    assert_eq!(a.property, NV_COMP_ANIM_PROP_OPACITY);
    assert_eq!(a.easing_kind, NV_COMP_ANIM_EASING_EASE_OUT);
    assert!((a.duration_ms - 300.0).abs() < 1e-3);
    assert!((a.from_f32 - 1.0).abs() < 1e-4);
    assert!((a.to_f32 - 0.2).abs() < 1e-4);

    // Published scene carries the model target value (0.2), not a CPU override of 1.0.
    let published_opacity = h.read(node, Visual::OPACITY).unwrap();
    assert!((published_opacity - 0.2).abs() < 1e-4);

    // Check TickDemand is AfterMs (around 300 ms).
    let o_mid = h.tick(50);
    assert!(
        matches!(o_mid.demand, TickDemand::AfterMs(ms) if (200..=300).contains(&ms)),
        "expected AfterMs(~250), got {:?}",
        o_mid.demand
    );

    // Wake once after the remaining duration (past MAX_DT_S=100ms): must settle cleanly.
    let o_done = h.tick(300);
    assert_eq!(o_done.demand, TickDemand::Idle);
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty(), "settled transition must be removed from compositor_animations");
}

#[test]
fn spring_transition_offload_and_retarget_bumps_generation() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_SPRING);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Transform>(n).translate_x(0.0);
        write_transitions(
            tx,
            n,
            &[TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy())],
        );
        n
    });
    let _ = h.tick(16);

    h.commit(|tx| {
        tx.edit::<Transform>(node).translate_x(100.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    let first = anims[0];
    assert_eq!(first.kind, NV_COMP_ANIM_KIND_SPRING);
    assert_eq!(first.property, NV_COMP_ANIM_PROP_TRANSLATE_X);
    assert!((first.from_f32 - 0.0).abs() < 1e-4);
    assert!((first.to_f32 - 100.0).abs() < 1e-4);
    assert!(first.spring_stiffness > 0.0 && first.spring_damping > 0.0 && first.spring_mass > 0.0);

    let o = h.tick(40);
    assert!(matches!(o.demand, TickDemand::AfterMs(_)), "expected AfterMs, got {:?}", o.demand);

    // Mid-flight retarget bumps generation and preserves velocity.
    h.commit(|tx| {
        tx.edit::<Transform>(node).translate_x(20.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    assert_ne!(anims[0].generation, first.generation, "retarget must bump generation");
    assert!((anims[0].to_f32 - 20.0).abs() < 1e-4);
}

#[test]
fn reduced_motion_strips_offloaded_keyframes_and_snaps_transitions() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_ALL);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_animations(
            tx,
            n,
            &[
                AnimationSpec::spin(),
                AnimationSpec::new(
                    "fade-and-spin",
                    1000,
                    [KeyframeStep::at(0.5).opacity(0.3).rotate_deg(180.0)],
                )
                .infinite()
                .reduced_motion(ReducedMotionBehavior::FadeOnly),
            ],
        );
        n
    });
    let _ = h.tick(16);
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 3, "spin rotate + fade-and-spin opacity & rotate");

    h.rt.set_reduced_motion(true).expect("set reduced motion");
    let o = h.tick(16);
    assert_eq!(o.demand, TickDemand::Idle);
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1, "only FadeOnly opacity track survives reduced motion");
    assert_eq!(anims[0].node_id, node);
    assert_eq!(anims[0].property, NV_COMP_ANIM_PROP_OPACITY);
}

#[test]
fn partial_caps_offload_supported_channels_and_keep_unsupported_on_cpu() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_TIMED | NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Typography>(n).color(nativeview_store::Rgba(ColorRgba::rgba(0, 0, 0, 255).to_u32()));
        write_transitions(
            tx,
            n,
            &[TransitionSpec::new(TransitionProperty::All, 200).easing(EasingCurve::Linear)],
        );
        n
    });
    let _ = h.tick(16);

    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(0.25);
        tx.edit::<Typography>(node).color(nativeview_store::Rgba(ColorRgba::rgba(255, 0, 0, 255).to_u32()));
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1, "only opacity is offloaded; TextColor has no compositor prop");
    assert_eq!(anims[0].property, NV_COMP_ANIM_PROP_OPACITY);

    // Because TextColor is still on CPU, TickDemand must remain NextFrame.
    let o = h.tick(16);
    assert_eq!(o.demand, TickDemand::NextFrame);
}

#[test]
fn mid_flight_retarget_after_sleep_reverses_from_elapsed_value() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_TIMED);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(
            tx,
            n,
            &[TransitionSpec::new(TransitionProperty::Opacity, 300).easing(EasingCurve::Linear)],
        );
        n
    });
    let _ = h.tick(16);

    // Start 300ms linear opacity 1.0 -> 0.0 at now_ms = 16.
    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(0.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    let gen0 = anims[0].generation;
    assert!((anims[0].from_f32 - 1.0).abs() < 1e-4);
    assert!((anims[0].to_f32 - 0.0).abs() < 1e-4);

    // Sleep 150ms (hook is not due; deadline is 316ms), then reverse to 1.0.
    let o_mid = h.tick(150);
    assert!(matches!(o_mid.demand, TickDemand::AfterMs(ms) if (140..=160).contains(&ms)));

    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(1.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    assert_ne!(anims[0].generation, gen0, "retarget must bump generation");
    assert!(
        (anims[0].from_f32 - 0.5).abs() < 0.05,
        "retarget after 150ms of 300ms linear must reverse from ~0.5, got {}",
        anims[0].from_f32
    );
    assert!((anims[0].to_f32 - 1.0).abs() < 1e-4);
}

#[test]
fn early_wake_at_16ms_does_not_settle_500ms_offloaded_transition() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_TIMED);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(
            tx,
            n,
            &[TransitionSpec::new(TransitionProperty::Opacity, 500).easing(EasingCurve::Linear)],
        );
        n
    });
    let _ = h.tick(16);

    // Start 500ms offloaded opacity transition.
    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(0.0);
        node
    });

    // Wake early at 16ms via an unrelated waker trigger (`frame_waker().wake_all()`).
    h.rt.frame_waker().wake_all();
    let o_early = h.tick(16);
    assert!(
        matches!(o_early.demand, TickDemand::AfterMs(ms) if (460..=490).contains(&ms)),
        "early wake at 16ms must NOT settle 500ms transition, got {:?}",
        o_early.demand
    );
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1, "transition must remain active after early wake");

    // Now sleep past the remaining 484ms -> settles cleanly.
    let o_done = h.tick(500);
    assert_eq!(o_done.demand, TickDemand::Idle);
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty());
}

#[test]
fn finite_forwards_offloaded_keyframes_sets_publish_dirty_and_clears_on_settle() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_animations(
            tx,
            n,
            &[AnimationSpec::new(
                "fade-hold",
                200,
                [KeyframeStep::at(0.0).opacity(1.0), KeyframeStep::at(1.0).opacity(0.25)],
            )
            .fill_mode(AnimationFillMode::Forwards)],
        );
        n
    });
    let o0 = h.tick(16);
    assert!(matches!(o0.demand, TickDemand::AfterMs(_)));
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);

    // Wake past 200ms: must publish (changed == true), remove compositor animation, and hold 0.25.
    let o_done = h.tick(250);
    assert_eq!(o_done.demand, TickDemand::Idle);
    assert!(o_done.changed, "finite Forwards offloaded keyframe must mark publish_dirty on settle");
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty(), "settled Forwards keyframe must be removed from compositor_animations");
    let held = h.read(node, Visual::OPACITY).unwrap();
    assert!((held - 0.25).abs() < 1e-3, "final Forwards pose must be held on CPU, got {held}");
}

#[test]
fn non_center_origin_keeps_rotate_scale_on_cpu_but_offloads_translate() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_ALL);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Transform>(n).origin_x(0.0).origin_y(0.0).rotate_deg(0.0);
        write_transitions(
            tx,
            n,
            &[TransitionSpec::new(TransitionProperty::Transform, 200).easing(EasingCurve::Linear)],
        );
        n
    });
    let _ = h.tick(16);

    // Rotate with origin (0, 0) must stay on CPU.
    h.commit(|tx| {
        tx.edit::<Transform>(node).rotate_deg(90.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty(), "rotate with origin != (0.5, 0.5) must stay on CPU");
    assert_eq!(h.tick(16).demand, TickDemand::NextFrame);

    // Settle rotation, then test keyframe rotate with origin (0, 0) -> must stay on CPU.
    for _ in 0..15 {
        let _ = h.tick(20);
    }
    h.commit(|tx| {
        write_animations(tx, node, &[AnimationSpec::spin()]);
        node
    });
    let o = h.tick(16);
    assert_eq!(o.demand, TickDemand::NextFrame, "spin() with origin != (0.5, 0.5) must stay on CPU");
    let (anims, _) = h.compositor_anims();
    assert!(anims.is_empty());

    // Clear spin, translate_x with origin (0, 0) CAN still offload.
    h.commit(|tx| {
        write_animations(tx, node, &[]);
        tx.edit::<Transform>(node).translate_x(40.0);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    assert_eq!(anims[0].property, NV_COMP_ANIM_PROP_TRANSLATE_X);
}

#[test]
fn pausing_infinite_keyframe_after_sleep_preserves_elapsed_ms() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        n
    });
    let _ = h.tick(16);

    // Sleep 250ms while infinite spin runs on compositor, then pause.
    let o = h.tick(250);
    assert_eq!(o.demand, TickDemand::Idle);
    h.commit(|tx| {
        write_animations(tx, node, &[AnimationSpec::spin().play_state(AnimationPlayState::Paused)]);
        node
    });
    let (anims, _) = h.compositor_anims();
    assert_eq!(anims.len(), 1);
    assert_eq!(anims[0].play_state, NV_COMP_ANIM_PLAY_PAUSED);
    assert!(
        (anims[0].elapsed_ms - 250.0).abs() < 20.0,
        "paused infinite keyframe must catch up elapsed_ms (~250ms), got {}",
        anims[0].elapsed_ms
    );
}

#[test]
fn transition_started_after_the_host_stopped_ticking_runs_its_full_duration() {
    let mut h = Harness::new(NV_COMP_ANIM_CAP_TRANSITION_TIMED);
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(tx, n, &[TransitionSpec::new(TransitionProperty::Opacity, 300).easing(EasingCurve::Linear)]);
        n
    });
    let _ = h.tick(16);
    // The host stops ticking the idle surface; 400 ms later a commit starts a 300 ms fade, which
    // the host compositor plays from then on. The commit must tell the hook the host's time now,
    // not the time of the last tick, or the first tick counts the idle time into the fade.
    std::thread::sleep(std::time::Duration::from_millis(400));
    h.commit(|tx| {
        tx.edit::<Visual>(node).opacity(0.0);
        node
    });
    let o = h.tick(400);
    assert!(matches!(o.demand, TickDemand::AfterMs(ms) if ms > 150), "still fading: {:?}", o.demand);
    assert_eq!(h.compositor_anims().0.len(), 1, "the host keeps animating the fade");
    let o = h.tick(350);
    assert_eq!(o.demand, TickDemand::Idle, "settles after the fade");
}
