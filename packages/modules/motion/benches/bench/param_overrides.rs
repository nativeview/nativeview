//! 120 Hz `NvParamOverride` benchmarks for 6 tactile controls × 5 active `ParamBinding`s
//! (30 active overrides):
//! - `MotionValueHook` (compositor path: Skia / TUI)
//! - `MotionValueTickHook` (native runtime / C-ABI publish path)
//! - `ParamOverrideStore::sample_into` (on-demand sampler path)
//!
//! Each hot path is guarded with `CountingAlloc == 0` before Criterion measures steady-state latency.

use std::hint::black_box;
use std::sync::Arc;

use criterion::Criterion;
use nativeview_abi::{xxh64, ColorRgba, NodeId, NvParamOverride};
use nativeview_compositor::{CompositorFrameHook, NodeTargets};
use nativeview_engine::{
    finalize_param_overrides_vec, FrameTickHook, ParamOverrideStore, ParamSamplerFn,
    ScenePublishOverrides, TickDemand,
};
use nativeview_motion::value::{
    with_repeat, with_timing, ColorMapping, Extrapolation, Repeat,
};
use nativeview_motion::{
    EasingCurve, MotionValueHook, MotionValueTickHook, MotionValues,
};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

const DT: f32 = 1.0 / 120.0;
const CONTROLS: usize = 6;
const PARAMS_PER_CONTROL: usize = 5;
const TOTAL_OVERRIDES: usize = CONTROLS * PARAMS_PER_CONTROL;

struct TactileParamScene {
    store: NodeStore,
    changes: ChangeSet,
    nodes: [NodeId; CONTROLS],
    values: MotionValues,
}

fn build_tactile_scene() -> TactileParamScene {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(480.0))
            .height(Length::points(360.0));
        let mut ids = [NodeId::NULL; CONTROLS];
        for id in &mut ids {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(120.0))
                .height(Length::points(44.0));
            tx.edit::<Visual>(n)
                .background(Rgba::rgb(24, 28, 36))
                .opacity(1.0);
            *id = n;
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
        ids
    };

    let values = MotionValues::new();
    let k_tilt = xxh64(b"uTilt", 0);
    let k_hover = xxh64(b"uHover", 0);
    let k_press = xxh64(b"uPress", 0);
    let k_value = xxh64(b"uValue", 0);
    let k_accent = xxh64(b"uAccent", 0);

    let accent_map = ColorMapping::interpolate(
        &[0.0, 1.0],
        &[ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(124, 58, 237)],
        Extrapolation::Clamp,
    );

    for (i, &node) in nodes.iter().enumerate() {
        let phase_ms = (i as u32) * 35;
        let tilt_x = values.create(-0.5);
        let tilt_y = values.create(0.5);
        let hover = values.create(0.0);
        let press = values.create(0.0);
        let val = values.create(0.1);
        let accent = values.derived_color(val, accent_map);

        tilt_x.animate(with_repeat(
            with_timing(0.5, 420 + phase_ms, EasingCurve::EaseInOut),
            Repeat::Infinite,
            true,
        ));
        tilt_y.animate(with_repeat(
            with_timing(-0.5, 380 + phase_ms, EasingCurve::EaseInOut),
            Repeat::Infinite,
            true,
        ));
        hover.animate(with_repeat(
            with_timing(1.0, 320 + phase_ms, EasingCurve::EaseOut),
            Repeat::Infinite,
            true,
        ));
        press.animate(with_repeat(
            with_timing(1.0, 260 + phase_ms, EasingCurve::Linear),
            Repeat::Infinite,
            true,
        ));
        val.animate(with_repeat(
            with_timing(0.95, 500 + phase_ms, EasingCurve::EaseInOut),
            Repeat::Infinite,
            true,
        ));

        assert!(values.bind_param_vec2(node, k_tilt, tilt_x, tilt_y));
        assert!(values.bind_param_f32(node, k_hover, hover));
        assert!(values.bind_param_f32(node, k_press, press));
        assert!(values.bind_param_f32(node, k_value, val));
        assert!(values.bind_param_color(node, k_accent, accent));
    }

    assert_eq!(
        values.with_arena_ref(|a| a.param_bindings().len()),
        TOTAL_OVERRIDES
    );

    TactileParamScene {
        store,
        changes,
        nodes,
        values,
    }
}

/// 120 Hz `MotionValueHook` ticking 6 controls × 5 active `ParamBinding`s (30 overrides).
fn compositor_hook_6x5(c: &mut Criterion) {
    let scene = build_tactile_scene();
    let mut hook = MotionValueHook::new(scene.values);
    let targets = |_: NodeId| NodeTargets {
        visual: Default::default(),
        transform: Default::default(),
        border_shape: Default::default(),
        filter: Default::default(),
        backdrop_filter: Default::default(),
    };
    hook.after_commit(&scene.store, &scene.changes, &targets);

    let mut comp = Vec::with_capacity(CONTROLS);
    let mut paint = Vec::with_capacity(CONTROLS);
    let mut param_dirty = Vec::with_capacity(CONTROLS);
    let mut all = Vec::with_capacity(TOTAL_OVERRIDES);

    // Warm up internal snapshot and dirty buffers.
    for _ in 0..4 {
        comp.clear();
        paint.clear();
        param_dirty.clear();
        all.clear();
        assert!(hook.advance_collecting(DT, &mut comp, &mut paint));
        hook.take_param_dirty(&mut param_dirty);
        hook.collect_all_param_overrides(&mut all);
        assert!(comp.is_empty() && paint.is_empty());
        assert_eq!(param_dirty.len(), CONTROLS);
        assert_eq!(all.len(), TOTAL_OVERRIDES);
    }

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..16 {
            comp.clear();
            paint.clear();
            param_dirty.clear();
            all.clear();
            let stepped = hook.advance_collecting(DT, &mut comp, &mut paint);
            hook.take_param_dirty(&mut param_dirty);
            hook.collect_all_param_overrides(&mut all);
            black_box((stepped, param_dirty.len(), all.len()));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state 120 Hz MotionValueHook (6x5 params) must allocate 0 bytes"
    );

    c.bench_function("motion_param_overrides_compositor_hook_6x5_120hz", |b| {
        b.iter(|| {
            comp.clear();
            paint.clear();
            param_dirty.clear();
            all.clear();
            let stepped = hook.advance_collecting(black_box(DT), &mut comp, &mut paint);
            hook.take_param_dirty(&mut param_dirty);
            hook.collect_all_param_overrides(&mut all);
            black_box((stepped, param_dirty.len(), all.len()))
        });
    });

    drop(hook);
    scene.values.close();
}

/// 120 Hz `MotionValueTickHook` ticking + collecting 6 controls × 5 active `ParamBinding`s
/// (30 overrides) into a reusable `ScenePublishOverrides` buffer.
fn tick_hook_6x5(c: &mut Criterion) {
    let mut scene = build_tactile_scene();
    let mut hook = MotionValueTickHook::new(scene.values);
    let mut ov = ScenePublishOverrides::default();
    ov.param_overrides.reserve(TOTAL_OVERRIDES);

    let mut now_ms = 0u64;
    for _ in 0..4 {
        now_ms = now_ms.wrapping_add(8);
        let mut tx = scene.store.tx();
        let demand = hook.tick(&mut tx, DT, now_ms);
        let _ = hook.take_publish_dirty();
        ov.clear();
        hook.collect_publish_overrides(&mut ov);
        finalize_param_overrides_vec(&mut ov.param_overrides);
        assert_eq!(demand, TickDemand::NextFrame);
        assert_eq!(ov.param_overrides.len(), TOTAL_OVERRIDES);
    }

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..16 {
            now_ms = now_ms.wrapping_add(8);
            let mut tx = scene.store.tx();
            let demand = hook.tick(&mut tx, DT, now_ms);
            let dirty = hook.take_publish_dirty();
            ov.clear();
            hook.collect_publish_overrides(&mut ov);
            finalize_param_overrides_vec(&mut ov.param_overrides);
            black_box((demand, dirty, ov.param_overrides.len()));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state 120 Hz MotionValueTickHook (6x5 params) must allocate 0 bytes"
    );

    c.bench_function("motion_param_overrides_tick_hook_6x5_120hz", |b| {
        b.iter(|| {
            now_ms = now_ms.wrapping_add(8);
            let mut tx = scene.store.tx();
            let demand = hook.tick(&mut tx, black_box(DT), black_box(now_ms));
            let dirty = hook.take_publish_dirty();
            ov.clear();
            hook.collect_publish_overrides(&mut ov);
            finalize_param_overrides_vec(&mut ov.param_overrides);
            black_box((demand, dirty, ov.param_overrides.len()))
        });
    });

    drop(hook);
    scene.values.close();
}

/// `ParamOverrideStore::sample_into` latency for single-control (5 overrides) and full-frame
/// 6-control (30 overrides) sampling against the 6×5 active `MotionValues` arena.
fn param_override_store_sample(c: &mut Criterion) {
    let scene = build_tactile_scene();
    let values = scene.values;
    let owner = values.sampler_owner_id();
    let param_store = ParamOverrideStore::new();
    let sampler: ParamSamplerFn = Arc::new(move |node, out| {
        values.with_arena(|a| {
            a.sync_clock();
            let animating = a.write_node_param_overrides(node, out);
            let _ = a.take_post_unlock_notify();
            animating
        })
    });
    param_store.register_sampler(owner, sampler);

    let mut out = Vec::<NvParamOverride>::with_capacity(PARAMS_PER_CONTROL * 2);
    for &node in &scene.nodes {
        let animating = param_store.sample_into(node, &mut out);
        assert!(animating, "active tactile control params must report animating");
        assert_eq!(out.len(), PARAMS_PER_CONTROL);
    }

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..16 {
            for &node in &scene.nodes {
                let animating = param_store.sample_into(node, &mut out);
                black_box((animating, out.len()));
            }
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ParamOverrideStore::sample_into must allocate 0 bytes"
    );

    let mut idx = 0usize;
    c.bench_function("motion_param_override_store_sample_into_1_control_5", |b| {
        b.iter(|| {
            let node = scene.nodes[idx];
            idx = (idx + 1) % CONTROLS;
            let animating = param_store.sample_into(black_box(node), &mut out);
            black_box((animating, out.len()))
        });
    });

    c.bench_function("motion_param_override_store_sample_into_6_controls_30", |b| {
        b.iter(|| {
            let mut total = 0usize;
            let mut any_anim = false;
            for &node in &scene.nodes {
                any_anim |= param_store.sample_into(black_box(node), &mut out);
                total += out.len();
            }
            black_box((any_anim, total))
        });
    });

    param_store.unregister_sampler(owner);
    drop(param_store);
    scene.values.close();
}

/// Registers the 120 Hz `NvParamOverride` benchmarks.
pub fn bench(c: &mut Criterion) {
    compositor_hook_6x5(c);
    tick_hook_6x5(c);
    param_override_store_sample(c);
}
