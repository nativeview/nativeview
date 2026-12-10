//! `MotionDriver` `@keyframes` and `@starting-style` through `SkiaBackend`'s retained compositor
//! scene: spin/pulse/bounce playback, pause, reduced motion, frame-0 mount entry, and
//! `CountingAlloc` steady-state guards.

use std::sync::Mutex;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{
    write_animations, write_starting_pose, write_transitions, AnimationPlayState, AnimationSpec,
    EasingCurve, KeyframeStep, MotionPose, TransitionProperty, TransitionSpec,
};
use nativeview_motion_skia::MotionDriver;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

struct Fixture {
    store: NodeStore,
    backend: SkiaBackend,
}

impl Fixture {
    fn new(build: impl FnOnce(&mut Transaction<'_>) -> Vec<NodeId>) -> (Self, Vec<NodeId>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let nodes = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(240.0));
            let nodes = build(&mut tx);
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
            nodes
        };
        let mut backend = SkiaBackend::new();
        backend.register_frame_hook(MotionDriver::new());
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 });
        backend.commit(&store, &changes).expect("commit");
        (Self { store, backend }, nodes)
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
    }

    fn advance(&mut self, ms: u32) {
        for _ in 0..ms {
            let _ = self.backend.advance_animations(&self.store, 0.001);
        }
    }

    fn transform(&self, id: NodeId) -> Transform2D {
        self.backend.scene().transform_for_node(id).map_or(Transform2D::IDENTITY, |t| t.local_transform)
    }

    fn opacity(&self, id: NodeId) -> f32 {
        self.backend.scene().effect_for_node(id).expect("effect").opacity
    }
}

fn sized(tx: &mut Transaction<'_>, h: f32) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(60.0)).height(Length::points(h));
    n
}

#[test]
fn spin_plays_pauses_without_frames_and_reduced_motion_removes_it() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut f, nodes) = Fixture::new(|tx| {
        let n = sized(tx, 40.0);
        write_animations(tx, n, &[AnimationSpec::spin()]);
        vec![n]
    });
    let n = nodes[0];
    assert!(f.backend.needs_next_frame());
    f.advance(250);
    let rot = f.transform(n).rotate_deg;
    assert!((rot - 90.0).abs() < 0.5, "quarter turn after 250 ms, got {rot}");

    f.edit(|tx| write_animations(tx, n, &[AnimationSpec::spin().play_state(AnimationPlayState::Paused)]));
    assert!(!f.backend.needs_next_frame(), "paused keyframes let the display link sleep");
    assert!((f.transform(n).rotate_deg - 90.0).abs() < 0.5, "paused pose kept");

    f.edit(|tx| write_animations(tx, n, &[AnimationSpec::spin()]));
    assert!(f.backend.needs_next_frame());
    f.backend.set_reduce_animations(&f.store, true);
    assert!(!f.backend.needs_next_frame(), "reduced motion removes infinite spins");
    assert!(f.transform(n).rotate_deg.abs() < 1e-4);
}

#[test]
fn pulse_and_percent_bounce_follow_their_curves_and_layout() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut f, nodes) = Fixture::new(|tx| {
        let a = sized(tx, 80.0);
        let b = sized(tx, 40.0);
        write_animations(tx, a, &[AnimationSpec::bounce()]);
        write_animations(tx, b, &[AnimationSpec::pulse().easing(EasingCurve::Linear)]);
        vec![a, b]
    });
    f.advance(1);
    let ty = f.transform(nodes[0]).translate_y;
    assert!((ty + 20.0).abs() < 0.5, "-25% of an 80 px box, got {ty}");
    f.advance(499);
    let op = f.opacity(nodes[1]);
    assert!((op - 0.75).abs() < 0.01, "pulse at 500 ms of 2 s, got {op}");
    f.edit(|tx| {
        tx.edit::<Layout>(nodes[0]).height(Length::points(40.0));
    });
    f.advance(500);
    let ty = f.transform(nodes[0]).translate_y;
    assert!((ty + 10.0).abs() < 0.5, "bounce follows the new 40 px height, got {ty}");
}

#[test]
fn starting_pose_paints_on_the_first_frame_then_transitions() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut f, nodes) = Fixture::new(|tx| {
        let n = sized(tx, 40.0);
        tx.edit::<Visual>(n).opacity(1.0);
        write_transitions(tx, n, &[TransitionSpec::new(TransitionProperty::All, 200).easing(EasingCurve::Linear)]);
        write_starting_pose(tx, n, Some(MotionPose::new().opacity(0.0).transform(Transform2D::scale(0.5))));
        vec![n]
    });
    let n = nodes[0];
    assert!(f.opacity(n).abs() < 1e-4, "frame 0 shows the starting opacity");
    assert!((f.transform(n).scale_x - 0.5).abs() < 1e-4, "frame 0 shows the starting scale");
    f.advance(100);
    assert!((f.opacity(n) - 0.5).abs() < 0.01);
    assert!((f.transform(n).scale_x - 0.75).abs() < 0.01);
    f.advance(120);
    assert!(!f.backend.needs_next_frame());
    assert!((f.opacity(n) - 1.0).abs() < 1e-4);
}

#[test]
fn keyframe_ticks_allocate_nothing_while_running_or_paused() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut f, nodes) = Fixture::new(|tx| {
        (0..16)
            .map(|_| {
                let n = sized(tx, 30.0);
                write_animations(tx, n, &[AnimationSpec::spin(), AnimationSpec::pulse(), AnimationSpec::bounce()]);
                n
            })
            .collect()
    });
    for _ in 0..4 {
        let _ = f.backend.advance_animations(&f.store, 1.0 / 120.0);
    }
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..240 {
            assert!(f.backend.advance_animations(&f.store, 1.0 / 120.0));
        }
    });
    assert_eq!((allocs, bytes), (0, 0), "120 Hz keyframe ticks must not allocate");
    assert!(f.transform(nodes[3]).rotate_deg.abs() > 1e-3);

    f.edit(|tx| {
        for &n in &nodes {
            let paused = [AnimationSpec::spin(), AnimationSpec::pulse(), AnimationSpec::bounce()]
                .map(|s| s.play_state(AnimationPlayState::Paused));
            write_animations(tx, n, &paused);
        }
    });
    assert!(!f.backend.needs_next_frame());
    let ((), AllocStats { allocs, .. }) = measure_allocs(|| {
        for _ in 0..60 {
            assert!(!f.backend.advance_animations(&f.store, 1.0 / 120.0));
        }
    });
    assert_eq!(allocs, 0, "paused keyframe frames must not allocate");
}

#[test]
fn mixed_paint_and_composite_keyframes_update_both_tiers() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut f, nodes) = Fixture::new(|tx| {
        let n = sized(tx, 40.0);
        tx.edit::<Visual>(n).opacity(1.0);
        let spec = AnimationSpec::new(
            "mixed",
            1000,
            [KeyframeStep::at(1.0).opacity(0.0).background(nativeview_abi::ColorRgba::rgb(255, 0, 0))],
        )
        .easing(EasingCurve::Linear);
        write_animations(tx, n, &[spec]);
        vec![n]
    });
    let n = nodes[0];
    f.advance(500);
    let op = f.opacity(n);
    assert!((op - 0.5).abs() < 0.01, "composite tier follows a mixed animation, got {op}");
    let bg = f.backend.animated_style(&f.store, n).expect("style").background;
    // Transparent -> red interpolates premultiplied: halfway is red at half alpha.
    assert!(bg.r == 255 && (i32::from(bg.a) - 128).abs() <= 2, "paint tier follows too, got {bg:?}");
}
