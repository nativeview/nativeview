//! `MotionValueHook` generic `NvParamOverride` support on `CompositorFrameHook` /
//! `CompositorFrameHookList` / `SkiaBackend`: param-only spring tick demand, `param_dirty`
//! routing without polluting `composite`/`paint`, shared `MotionValue` dual routing, reduced
//! motion snapping, commit/removal pruning, and positive-controlled `CountingAlloc == 0`.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::{xxh64, ColorRgba, NodeId, NvParamOverride, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_compositor::{CompositorFrameHook, CompositorFrameHookList, NodeTargets};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::value::{with_repeat, with_spring, with_timing, MotionChannel, Repeat};
use nativeview_motion::{EasingCurve, MotionValueHook, MotionValues, SpringSpec};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

const DT: f32 = 1.0 / 120.0;
static SERIAL: Mutex<()> = Mutex::new(());

fn setup_store() -> (NodeStore, NodeId, NodeId, ChangeSet) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let a = tx.create();
        let b = tx.create();
        for n in [a, b] {
            tx.edit::<Layout>(n)
                .width(Length::points(40.0))
                .height(Length::points(40.0));
            tx.edit::<Visual>(n).background(Rgba::rgb(20, 30, 40)).opacity(1.0);
        }
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };
    (store, a, b, changes)
}

#[test]
fn param_only_spring_drives_tick_demand_and_param_dirty_without_touching_composite_or_paint() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, a, b, changes) = setup_store();
    let values = MotionValues::new();
    let mut hooks = CompositorFrameHookList::default();
    hooks.register(MotionValueHook::new(values));

    let targets = |_: NodeId| NodeTargets {
        visual: Default::default(),
        transform: Default::default(),
        border_shape: Default::default(),
        filter: Default::default(),
        backdrop_filter: Default::default(),
    };
    hooks.after_commit(&store, &changes, &targets);
    assert!(!hooks.has_param_overrides());
    assert!(!hooks.needs_next_frame());

    // Bind a param-only spring on `a`.
    let tilt = values.create(0.0);
    let key = xxh64(b"uTilt", 0);
    assert!(values.bind_param_f32(a, key, tilt));
    assert!(hooks.needs_next_frame(), "new param binding requests a frame");

    let (mut comp, mut paint, mut rect, mut param) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (changed, full_sync) = hooks.advance_collecting(DT, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(changed);
    assert!(!full_sync, "param-only update must NOT trigger full scene sync");
    assert!(comp.is_empty(), "param-only update must NOT mark composite dirty");
    assert!(paint.is_empty(), "param-only update must NOT mark paint dirty");
    assert!(rect.is_empty());
    assert_eq!(param, vec![a]);
    assert!(hooks.has_param_overrides());
    assert_eq!(hooks.param_overrides(a), &[NvParamOverride::f32(a, key, 0.0)]);
    assert!(!hooks.needs_next_frame(), "idle once settled initial bind published");

    // Start spring animation on param-only value.
    tilt.animate(with_spring(1.0, SpringSpec::snappy()));
    assert!(hooks.needs_next_frame());
    let mut ticks = 0usize;
    while hooks.needs_next_frame() && ticks < 2000 {
        comp.clear();
        paint.clear();
        rect.clear();
        param.clear();
        let (stepped, full) = hooks.advance_collecting(DT, &mut comp, &mut paint, &mut rect, &mut param);
        assert!(!full);
        assert!(comp.is_empty(), "param-only spring never marks composite dirty");
        assert!(paint.is_empty(), "param-only spring never marks paint dirty");
        if stepped {
            assert_eq!(param, vec![a]);
        }
        ticks += 1;
    }
    assert!(!hooks.needs_next_frame(), "sleeps once param spring settles");
    assert_eq!(hooks.param_overrides(a), &[NvParamOverride::f32(a, key, 1.0)]);

    // Shared `MotionValue`: bind `tilt` ALSO to `TranslateY` on `a`, and bind color param on `b`.
    values.bind(a, MotionChannel::TranslateY, tilt);
    let col = values.create_color(ColorRgba::rgba(255, 128, 0, 255));
    let col_key = xxh64(b"uTint", 0);
    assert!(values.bind_param_color(b, col_key, col));
    tilt.set(25.0);

    comp.clear();
    paint.clear();
    rect.clear();
    param.clear();
    let (stepped, full) = hooks.advance_collecting(DT, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(stepped && !full);
    assert_eq!(comp, vec![a], "channel side routed to composite");
    assert!(paint.is_empty());
    assert!(param.contains(&a) && param.contains(&b), "both param nodes dirtied: {param:?}");

    let mut all = Vec::new();
    hooks.collect_all_param_overrides(&mut all);
    assert_eq!(all.len(), 2);

    // Reduced motion snaps an in-flight param animation and reports `param_dirty`.
    tilt.animate(with_timing(200.0, 1000, EasingCurve::Linear));
    comp.clear();
    paint.clear();
    rect.clear();
    param.clear();
    let (reduced_changed, full) =
        hooks.set_reduce_animations_collecting(&store, true, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(reduced_changed && !full);
    assert!(param.contains(&a));
    assert_eq!(hooks.param_overrides(a), &[NvParamOverride::f32(a, key, 200.0)]);

    // Unbinding clears snapshot and reports `a` in `param_dirty`.
    values.unbind_param_key(a, key);
    comp.clear();
    paint.clear();
    rect.clear();
    param.clear();
    let (unbind_changed, full) = hooks.advance_collecting(DT, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(unbind_changed && !full);
    assert!(comp.is_empty());
    assert_eq!(param, vec![a]);
    assert!(hooks.param_overrides(a).is_empty());

    // Removing `b` in commit prunes `b`'s param override from snapshot.
    let mut rm_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[a]);
        tx.remove(b);
        tx.commit_into(&mut rm_changes);
    }
    hooks.after_commit(&store, &rm_changes, &targets);
    assert!(!hooks.has_param_overrides());
}

#[test]
fn param_only_compositor_hook_120hz_steady_state_is_zero_alloc() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control proving `measure_allocs` catches real heap allocations.
    let ((), AllocStats { allocs: probe_a, bytes: probe_b, .. }) = measure_allocs(|| {
        let v = black_box(vec![42u8; 256]);
        black_box(v);
    });
    assert!(probe_a >= 1 && probe_b >= 256);

    let (store, a, b, changes) = setup_store();
    let values = MotionValues::new();
    let mut hook = MotionValueHook::new(values);
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionValueHook::new(values));
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");

    let targets = |_: NodeId| NodeTargets {
        visual: Default::default(),
        transform: Default::default(),
        border_shape: Default::default(),
        filter: Default::default(),
        backdrop_filter: Default::default(),
    };
    hook.after_commit(&store, &changes, &targets);

    let p1 = values.create(0.0);
    let p2 = values.create(1.0);
    let k1 = xxh64(b"uPhase", 0);
    let k2 = xxh64(b"uVec", 0);
    assert!(values.bind_param_f32(a, k1, p1));
    assert!(values.bind_param_vec2(b, k2, p1, p2));
    p1.animate(with_repeat(with_timing(10.0, 400, EasingCurve::Linear), Repeat::Infinite, true));
    p2.animate(with_repeat(with_timing(5.0, 300, EasingCurve::EaseInOut), Repeat::Infinite, true));

    let mut comp = Vec::with_capacity(8);
    let mut paint = Vec::with_capacity(8);
    let mut param = Vec::with_capacity(8);
    let mut all = Vec::with_capacity(8);
    // Warm up internal snapshot and dirty vec capacities.
    for _ in 0..4 {
        comp.clear();
        paint.clear();
        param.clear();
        assert!(hook.advance_collecting(DT, &mut comp, &mut paint));
        hook.take_param_dirty(&mut param);
        all.clear();
        hook.collect_all_param_overrides(&mut all);
    }

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..120 {
            comp.clear();
            paint.clear();
            param.clear();
            assert!(hook.advance_collecting(DT, &mut comp, &mut paint));
            assert!(comp.is_empty() && paint.is_empty());
            hook.take_param_dirty(&mut param);
            assert_eq!(param.len(), 2);
            all.clear();
            hook.collect_all_param_overrides(&mut all);
            assert_eq!(all.len(), 2);
            black_box(hook.param_overrides(a));
            black_box(hook.param_overrides(b));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state 120 Hz param-only MotionValueHook must allocate 0 bytes"
    );

    // Also confirm SkiaBackend advances cleanly with Transform untouched.
    assert!(backend.advance_animations(&store, DT));
    assert!(store.try_row::<Transform>(a).is_none());
}
