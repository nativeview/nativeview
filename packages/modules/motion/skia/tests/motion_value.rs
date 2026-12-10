//! `MotionValueSkiaHook` on a real `SkiaBackend`: bound motion values drive the retained
//! compositor scene (transform + opacity on the composite tier, colors on the paint tier) with
//! zero allocations at 120 Hz and no `NodeStore` commits, then let the display link sleep.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::retained::SceneDirtyKind;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::value::{with_repeat, with_spring, with_timing, ColorMapping, Extrapolation, MotionChannel, Repeat, ScalarMapping};
use nativeview_motion::{EasingCurve, MotionValues, SpringSpec};
use nativeview_motion_skia::{MotionDriver, MotionValueSkiaHook};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

fn backend_with(values: MotionValues) -> SkiaBackend {
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.register_frame_hook(MotionValueSkiaHook::new(values));
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 });
    backend
}

fn boxes(store: &mut NodeStore, count: usize) -> (Vec<NodeId>, ChangeSet) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(240.0));
    let nodes: Vec<NodeId> = (0..count).map(|_| tx.create()).collect();
    for &n in &nodes {
        tx.edit::<Layout>(n).width(Length::points(20.0)).height(Length::points(20.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(10, 10, 10)).opacity(1.0);
        tx.edit::<Transform>(n).translate_y(3.0);
    }
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut changes);
    (nodes, changes)
}

#[test]
fn bound_values_drive_the_compositor_scene_and_sleep_when_settled() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let values = MotionValues::new();
    let mut backend = backend_with(values);
    let mut store = NodeStore::new();
    let (nodes, changes) = boxes(&mut store, 1);
    backend.commit(&store, &changes).expect("commit");
    let node = nodes[0];

    let x = values.create(0.0);
    let fade = values.derived(x, ScalarMapping::interpolate(&[0.0, 100.0], &[1.0, 0.5], Extrapolation::Clamp));
    values.bind(node, MotionChannel::TranslateX, x);
    values.bind(node, MotionChannel::Opacity, fade);
    assert!(backend.needs_next_frame(), "a new binding repaints");
    backend.advance_animations(&store, 1.0 / 120.0);
    assert!(!backend.needs_next_frame(), "nothing animates yet");

    x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    assert!(backend.needs_next_frame());
    assert!(backend.advance_animations(&store, 0.1));
    let tf = backend.scene().transform_for_node(node).expect("transform").local_transform;
    assert!((tf.translate_x - 50.0).abs() < 1e-3, "{}", tf.translate_x);
    assert_eq!(tf.translate_y, 3.0, "unbound channels keep the authored transform");
    let opacity = backend.scene().effect_for_node(node).expect("effect").opacity;
    assert!((opacity - 0.75).abs() < 1e-4, "{opacity}");
    assert_eq!(backend.scene().stats().last_dirty_kind, Some(SceneDirtyKind::CompositeOnly));

    while backend.needs_next_frame() {
        backend.advance_animations(&store, 1.0 / 120.0);
    }
    let tf = backend.scene().transform_for_node(node).expect("transform").local_transform;
    assert_eq!(tf.translate_x, 100.0);
    assert!(store.try_row::<Transform>(node).is_some_and(|t| t.translate_x() == 0.0), "store untouched");

    // A synchronous set (drag) repaints on the next frame.
    x.set(-30.0);
    assert!(backend.needs_next_frame());
    backend.advance_animations(&store, 1.0 / 120.0);
    let tf = backend.scene().transform_for_node(node).expect("transform").local_transform;
    assert_eq!(tf.translate_x, -30.0);

    // Color bindings repaint on the paint tier.
    let tint = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 1.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    values.bind(node, MotionChannel::Background, tint);
    backend.advance_animations(&store, 1.0 / 120.0);
    x.animate(with_spring(1.0, SpringSpec::snappy()));
    backend.advance_animations(&store, 1.0 / 120.0);
    assert_ne!(backend.scene().stats().last_dirty_kind, Some(SceneDirtyKind::CompositeOnly));

    // Unbinding restores the authored transform.
    values.unbind(node, MotionChannel::TranslateX);
    while backend.needs_next_frame() {
        backend.advance_animations(&store, 1.0 / 120.0);
    }
    let tf = backend.scene().transform_for_node(node).expect("transform").local_transform;
    assert_eq!(tf.translate_x, 0.0);
}

#[test]
fn hundred_plus_bound_values_at_120hz_allocate_nothing() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let values = MotionValues::new();
    let mut backend = backend_with(values);
    let mut store = NodeStore::new();
    let (nodes, changes) = boxes(&mut store, 48);
    backend.commit(&store, &changes).expect("commit");

    let mut sources = Vec::new();
    for (i, &n) in nodes.iter().enumerate() {
        let x = values.create(0.0);
        let follower = values.spring(x, SpringSpec::gentle());
        let fade = values.derived(follower, ScalarMapping::Affine { scale: -0.004, offset: 1.0 });
        values.bind(n, MotionChannel::TranslateX, follower);
        values.bind(n, MotionChannel::Opacity, fade);
        values.bind(n, MotionChannel::RotateDeg, x);
        let period = 300 + (i as u32 % 5) * 50;
        x.animate(with_repeat(with_timing(100.0, period, EasingCurve::EaseInOut), Repeat::Infinite, true));
        sources.push(x);
    }
    for _ in 0..4 {
        backend.advance_animations(&store, 1.0 / 120.0);
    }
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..120 {
            assert!(backend.advance_animations(&store, 1.0 / 120.0));
            black_box(backend.scene().transform_for_node(nodes[0]));
        }
    });
    assert_eq!((allocs, bytes), (0, 0), "steady-state 120 Hz MotionValueSkiaHook frames must not allocate");
    assert_eq!(backend.scene().stats().last_dirty_kind, Some(SceneDirtyKind::CompositeOnly));

    for x in &sources {
        x.cancel();
    }
    for _ in 0..2000 {
        if !backend.needs_next_frame() {
            break;
        }
        backend.advance_animations(&store, 1.0 / 120.0);
    }
    assert!(!backend.needs_next_frame(), "display link sleeps once settled");
    let ((), AllocStats { allocs, .. }) = measure_allocs(|| {
        for _ in 0..30 {
            black_box(backend.needs_next_frame());
        }
    });
    assert_eq!(allocs, 0);
}
