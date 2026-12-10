//! End-to-end `@keyframes` (`nv.res.animations`) and `@starting-style` (`nv.res.starting_pose`)
//! tests for [`DeclarativeMotionTickHook`] inside [`SurfaceRuntime`] and across the C ABI,
//! reading published `NvSceneView` slabs, with `CountingAlloc` steady-state proofs.

use super::c_abi_declarative_runtime::CAbiRuntime;
use super::common::{make_runtime, read_prop, submit_delta};
use nativeview_abi::{NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME};
use nativeview_motion::{
    write_animations, write_starting_pose, write_transitions, AnimationFillMode,
    AnimationPlayState, AnimationSpec, DeclarativeMotionTickHook, EasingCurve, KeyframeStep,
    MotionPose, ReducedMotionBehavior, TransitionProperty, TransitionSpec,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;
use nv_runtime::{SurfaceRuntime, TickDemand, TickPriority};

struct Harness {
    handle: nativeview_motion::DeclarativeMotionHandle,
    now_ms: u64,
    rt: SurfaceRuntime,
    src: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Harness {
    fn new() -> Self {
        let mut rt = make_runtime();
        let hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        let (_id, waker) = rt
            .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
            .expect("add hook");
        handle.bind_waker(waker);
        Self { handle, now_ms: 0, rt, src: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() }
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

    /// Advances `ms` milliseconds in 10 ms frames (the runtime clamps long frames); returns the
    /// last frame's outcome.
    fn advance(&mut self, ms: u64) -> nv_runtime::TickOutcome {
        let mut last = None;
        let mut left = ms;
        while left > 0 {
            let step = left.min(10);
            left -= step;
            self.now_ms += step;
            last = Some(self.rt.tick_ex(step as f32 / 1000.0, self.now_ms).expect("tick"));
        }
        last.expect("advance at least one frame")
    }

    fn read<V: nativeview_store::ScalarField>(&self, node: NodeId, field: nativeview_store::Prop<impl nativeview_store::NvTable, V>) -> Option<V> {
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
fn spin_rotates_every_frame_then_pause_holds_the_pose_at_idle() {
    let mut h = Harness::new();
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Transform>(n).translate_x(10.0);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        n
    });
    let o = h.advance(250);
    assert!(o.changed);
    assert_eq!(o.demand, TickDemand::NextFrame, "infinite animations keep ticking");
    let rot = h.read(node, Transform::ROTATE_DEG).expect("rotation published");
    assert!((rot - 90.0).abs() < 1e-2, "quarter turn after 250 ms, got {rot}");
    assert!((h.read(node, Transform::TRANSLATE_X).unwrap() - 10.0).abs() < 1e-4, "authored axes kept");
    let _ = h.advance(1000);
    let rot = h.read(node, Transform::ROTATE_DEG).unwrap();
    assert!((rot - 90.0).abs() < 1e-2, "a full extra cycle lands on the same angle, got {rot}");

    h.commit(|tx| {
        write_animations(tx, node, &[AnimationSpec::spin().play_state(AnimationPlayState::Paused)]);
        node
    });
    let o = h.advance(500);
    assert_eq!(o.demand, TickDemand::Idle, "paused animations sleep");
    let held = h.read(node, Transform::ROTATE_DEG).unwrap();
    assert!((held - 90.0).abs() < 1e-2, "paused pose retained, got {held}");

    h.commit(|tx| {
        write_animations(tx, node, &[]);
        node
    });
    let o = h.advance(10);
    assert_eq!(o.demand, TickDemand::Idle);
    let rot = h.read(node, Transform::ROTATE_DEG).unwrap_or(0.0);
    assert!(rot.abs() < 1e-4, "removing the animation restores the authored transform, got {rot}");
}

#[test]
fn percent_bounce_follows_the_laid_out_height_and_fill_none_ends_cleanly() {
    let mut h = Harness::new();
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(0.9);
        write_animations(
            tx,
            n,
            &[
                AnimationSpec::bounce(),
                AnimationSpec::new("fade", 100, [KeyframeStep::at(0.0).opacity(0.0)]).easing(EasingCurve::Linear),
            ],
        );
        n
    });
    let _ = h.rt.tick_ex(1.0 / 1000.0, 1).expect("tick");
    h.now_ms = 1;
    let ty = h.read(node, Transform::TRANSLATE_Y).expect("bounce published");
    assert!((ty + 20.0).abs() < 0.5, "-25% of the 80 px box, got {ty}");
    let _ = h.advance(50);
    let op = h.read(node, Visual::OPACITY).unwrap();
    assert!((op - 0.45).abs() < 0.02, "fade halfway toward the authored 0.9, got {op}");
    let _ = h.advance(100);
    assert!((h.read(node, Visual::OPACITY).unwrap() - 0.9).abs() < 1e-4, "fill none restores the authored value");
}

#[test]
fn starting_pose_shows_on_the_first_frame_and_transitions_to_the_authored_value() {
    let mut h = Harness::new();
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Transform>(n).translate_y(0.0);
        write_transitions(
            tx,
            n,
            &[
                TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
                TransitionSpec::new(TransitionProperty::Transform, 200).easing(EasingCurve::Linear),
            ],
        );
        write_starting_pose(tx, n, Some(MotionPose::new().opacity(0.0).transform(Transform2D::translate(0.0, 24.0))));
        n
    });
    // The commit frame (before any tick) already shows the starting pose: no flash.
    assert!(h.read(node, Visual::OPACITY).unwrap().abs() < 1e-4);
    assert!((h.read(node, Transform::TRANSLATE_Y).unwrap() - 24.0).abs() < 1e-4);
    let o = h.advance(100);
    assert_eq!(o.demand, TickDemand::NextFrame);
    assert!((h.read(node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
    assert!((h.read(node, Transform::TRANSLATE_Y).unwrap() - 12.0).abs() < 1e-2);
    let o = h.advance(100);
    assert_eq!(o.demand, TickDemand::Idle);
    assert!((h.read(node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);

    // A node that only gains a starting pose later (not newly created) does not re-enter.
    h.commit(|tx| {
        write_starting_pose(tx, node, Some(MotionPose::new().opacity(0.3)));
        node
    });
    assert!((h.read(node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
}

#[test]
fn reduced_motion_resolves_keyframes_per_behavior() {
    let mut h = Harness::new();
    let finite = AnimationSpec::new("f", 1000, [KeyframeStep::at(1.0).opacity(0.2)])
        .easing(EasingCurve::Linear)
        .fill_mode(AnimationFillMode::Forwards);
    let (spin, end, fade) = {
        let mut ids = [NodeId::NULL; 3];
        h.commit(|tx| {
            for (i, spec) in [
                AnimationSpec::spin(),
                finite.clone(),
                AnimationSpec::pulse().easing(EasingCurve::Linear).reduced_motion(ReducedMotionBehavior::FadeOnly),
            ]
            .into_iter()
            .enumerate()
            {
                let n = tx.create();
                tx.edit::<Layout>(n).width(Length::points(10.0)).height(Length::points(10.0));
                write_animations(tx, n, &[spec]);
                ids[i] = n;
            }
            tx.set_children(NodeId::ROOT, &ids);
            ids[0]
        });
        (ids[0], ids[1], ids[2])
    };
    let _ = h.advance(250);
    h.rt.set_reduced_motion(true).expect("reduce");
    let _ = h.advance(500);
    assert!(h.read(spin, Transform::ROTATE_DEG).unwrap_or(0.0).abs() < 1e-4, "infinite spin removed");
    assert!((h.read(end, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-4, "finite fill-forwards ends");
    let op = h.read(fade, Visual::OPACITY).unwrap();
    // 750 ms of the 2 s linear pulse: 37.5 % of the 1.0 -> 0.5 half-cycle.
    assert!((op - 0.625).abs() < 1e-3, "pulse keeps fading under FadeOnly, got {op}");
    let o = h.advance(500);
    assert_eq!(o.demand, TickDemand::NextFrame, "FadeOnly keeps playing");
    h.rt.set_reduced_motion(false).expect("full");
    let _ = h.advance(130);
    let rot = h.read(spin, Transform::ROTATE_DEG).unwrap();
    assert!(rot > 1.0, "spin resumes once motion is allowed again, got {rot}");
}

#[test]
fn keyframe_ticks_allocate_nothing_while_active_and_while_paused() {
    let mut h = Harness::new();
    let node = h.commit(|tx| {
        let n = boxed(tx);
        write_animations(tx, n, &[AnimationSpec::spin(), AnimationSpec::pulse(), AnimationSpec::bounce()]);
        n
    });
    for frame in 1..=8u64 {
        let _ = h.rt.tick_ex(1.0 / 120.0, frame * 8);
    }
    let ((), active) = count_allocs(|| {
        for frame in 9..=248u64 {
            let o = h.rt.tick_ex(1.0 / 120.0, frame * 8).expect("tick");
            assert_eq!(o.demand, TickDemand::NextFrame);
            let guard = h.rt.acquire_scene().expect("acquire");
            assert!(read_prop(guard.view(), node, Transform::ROTATE_DEG).unwrap().is_finite());
        }
    });
    assert_eq!(active, 0, "120 Hz keyframe ticks + publish must not allocate (got {active})");

    h.commit(|tx| {
        let paused = [AnimationSpec::spin(), AnimationSpec::pulse(), AnimationSpec::bounce()]
            .map(|s| s.play_state(AnimationPlayState::Paused));
        write_animations(tx, node, &paused);
        node
    });
    let _ = h.rt.tick_ex(1.0 / 120.0, 2000);
    let ((), idle) = count_allocs(|| {
        for frame in 0..60u64 {
            let o = h.rt.tick_ex(1.0 / 120.0, 2008 + frame * 8).expect("tick");
            assert_eq!(o.demand, TickDemand::Idle);
            assert!(!o.changed);
        }
    });
    assert_eq!(idle, 0, "paused keyframe frames must not allocate (got {idle})");
}

#[test]
fn c_abi_keyframes_and_starting_pose_cross_the_commit_view() {
    let rt = CAbiRuntime::new();
    let _hook = rt.install_motion();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let (spin, entering) = {
        let mut tx = src.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            tx.edit::<Layout>(n).width(Length::points(40.0)).height(Length::points(40.0));
        }
        write_animations(&mut tx, a, &[AnimationSpec::spin()]);
        tx.edit::<Visual>(b).opacity(1.0);
        write_transitions(&mut tx, b, &[TransitionSpec::new(TransitionProperty::Opacity, 100).easing(EasingCurve::Linear)]);
        write_starting_pose(&mut tx, b, Some(MotionPose::new().opacity(0.0)));
        tx.commit_into(&mut changes);
        (a, b)
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    rt.with_scene(|v| assert!(read_prop(v, entering, Visual::OPACITY).unwrap().abs() < 1e-4));
    let mut o = rt.tick_ex(0.01, 10);
    for frame in 2..=5u64 {
        o = rt.tick_ex(0.01, frame * 10);
    }
    assert_eq!(o.demand, NV_TICK_DEMAND_NEXT_FRAME);
    rt.with_scene(|v| {
        assert!((read_prop(v, spin, Transform::ROTATE_DEG).unwrap() - 18.0).abs() < 1e-2);
        assert!((read_prop(v, entering, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
    });
    // Let the entry transition settle (its first settle report grows the settled list once).
    for frame in 0..30u64 {
        let _ = rt.tick_ex(1.0 / 120.0, 60 + frame * 8);
    }
    let ((), allocs) = count_allocs(|| {
        for frame in 30..150u64 {
            let o = rt.tick_ex(1.0 / 120.0, 60 + frame * 8);
            assert_eq!(o.demand, NV_TICK_DEMAND_NEXT_FRAME);
        }
    });
    assert_eq!(allocs, 0, "C-ABI keyframe ticks must not allocate (got {allocs})");
    {
        let mut tx = src.tx();
        write_animations(&mut tx, spin, &[]);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let o = rt.tick_ex(1.0 / 60.0, 2000);
    assert_eq!(o.demand, NV_TICK_DEMAND_IDLE);
}

#[test]
fn exit_hold_installs_while_an_infinite_keyframe_animation_runs() {
    let mut h = Harness::new();
    let node = h.commit(|tx| {
        let n = boxed(tx);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(tx, n, &[TransitionSpec::new(TransitionProperty::Opacity, 100).easing(EasingCurve::Linear)]);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        n
    });
    let _ = h.advance(20);
    h.handle.trigger_exit(node, MotionPose::new().opacity(0.0));
    let _ = h.advance(150);
    assert!(h.read(node, Visual::OPACITY).unwrap().abs() < 1e-4, "exit pose held");
    let rot_a = h.read(node, Transform::ROTATE_DEG).unwrap();
    let o = h.advance(100);
    assert_eq!(o.demand, TickDemand::NextFrame, "the spin keeps running");
    assert!(h.read(node, Visual::OPACITY).unwrap().abs() < 1e-4, "hold survives keyframe frames");
    assert!((h.read(node, Transform::ROTATE_DEG).unwrap() - rot_a).abs() > 1.0, "spin still advances");
}
