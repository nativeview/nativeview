//! Generic `NvParamOverride` bindings on `MotionValues` / `MotionValueArena`, `NodeMotionExt`
//! `.motion_param*` modifiers, shared `MotionValue` dual channel+param delivery, and C-ABI
//! `AppTickHook` / `SurfaceRuntime` end-to-end param override publication (`CountingAlloc == 0`).

use std::hint::black_box;
use std::sync::{Arc, Mutex, PoisonError};

use nativeview_abi::{
    xxh64, ColorRgba, FrameId, NodeId, NvParamOverride, NvSceneView, SurfaceId, ValidatedEvents,
    NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32,
    NV_PARAM_OVERRIDE_KIND_MAX, NV_PARAM_OVERRIDE_VEC2, NV_PARAM_OVERRIDE_VEC3,
    NV_PARAM_OVERRIDE_VEC4,
};
use nativeview_engine::{
    FrameTickHook, NvApp, ScenePublishOverrides, TickDemand, TickHookRegistrar, Viewport,
};
use nativeview_motion::value::{
    lane_count_for_kind, with_spring, with_timing, ColorMapping, Extrapolation, MotionChannel,
    MotionValueId, ParamBinding, ScalarMapping,
};
use nativeview_motion::{
    install_tick_hooks, EasingCurve, MotionValueTickHook, MotionValues, SpringSpec,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};
use nv_runtime::app::NvAppAdapter;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

const DT: f32 = 1.0 / 120.0;
static ALLOC_SERIAL: Mutex<()> = Mutex::new(());

fn scene_param_overrides(view: &NvSceneView) -> Vec<NvParamOverride> {
    if view.param_overrides.is_null() || view.param_override_count == 0 {
        return Vec::new();
    }
    // SAFETY: `param_overrides` is valid for `param_override_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(view.param_overrides, view.param_override_count as usize) }
        .to_vec()
}

fn scene_dirty_indices(view: &NvSceneView) -> Vec<u32> {
    if view.dirty_indices.is_null() || view.dirty_count == 0 {
        return Vec::new();
    }
    // SAFETY: `dirty_indices` is valid for `dirty_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) }
        .to_vec()
}

#[test]
fn all_six_param_kinds_derived_chains_and_clamping() {
    assert_eq!(core::mem::size_of::<ParamBinding>(), 32);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_F32), 1);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_VEC2), 2);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_VEC3), 3);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_VEC4), 4);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_COLOR_RGBA), 1);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_I32), 1);
    assert_eq!(lane_count_for_kind(NV_PARAM_OVERRIDE_KIND_MAX + 1), 0);

    let values = MotionValues::new();
    let node = NodeId::new(12, 1);

    let s = values.create(0.25);
    let derived_s = values.derived(
        s,
        ScalarMapping::interpolate(&[0.0, 1.0], &[10.0, 20.0], Extrapolation::Clamp),
    );
    let vx = values.create(1.0);
    let vy = values.create(-2.5);
    let vz = values.create(3.5);
    let vw = values.create(4.25);
    let col = values.derived_color(
        s,
        ColorMapping::interpolate(
            &[0.0, 1.0],
            &[ColorRgba::rgba(0, 0, 0, 255), ColorRgba::rgba(255, 128, 0, 255)],
            Extrapolation::Clamp,
        ),
    );
    let neg_i = values.create(-42.6);
    let big_i = values.create(1.0e20);
    let low_i = values.create(-1.0e20);

    assert!(values.bind_param_f32(node, 1, derived_s));
    assert!(values.bind_param_vec2(node, 2, vx, vy));
    assert!(values.bind_param_vec3(node, 3, vx, vy, vz));
    assert!(values.bind_param_vec4(node, 4, vx, vy, vz, vw));
    assert!(values.bind_param_color(node, 5, col));
    assert!(values.bind_param_i32(node, 6, neg_i));
    assert!(values.bind_param_i32(node, 7, big_i));
    assert!(values.bind_param_i32(node, 8, low_i));

    s.set(1.0);
    let mut out = Vec::new();
    let animating = values.with_arena_ref(|a| a.write_node_param_overrides(node, &mut out));
    assert!(!animating, "single settled set has no active animation");
    assert_eq!(out.len(), 8);
    assert_eq!(out[0], NvParamOverride::f32(node, 1, 20.0));
    assert_eq!(out[1], NvParamOverride::vec2(node, 2, [1.0, -2.5]));
    assert_eq!(out[2], NvParamOverride::vec3(node, 3, [1.0, -2.5, 3.5]));
    assert_eq!(out[3], NvParamOverride::vec4(node, 4, [1.0, -2.5, 3.5, 4.25]));
    assert_eq!(
        out[4],
        NvParamOverride::color_rgba(node, 5, [1.0, 128.0 / 255.0, 0.0, 1.0])
    );
    assert_eq!(out[5].kind, NV_PARAM_OVERRIDE_I32);
    assert_eq!(out[5].as_i32(), -43);
    assert_eq!(out[6].as_i32(), i32::MAX);
    assert_eq!(out[7].as_i32(), i32::MIN);

    // Derived value fed by an animating source reports `any_animating == true` until settled.
    s.animate(with_spring(0.0, SpringSpec::snappy()));
    out.clear();
    assert!(values.with_arena_ref(|a| a.write_node_param_overrides(node, &mut out)));
    while values.tick(DT) {}
    out.clear();
    assert!(!values.with_arena_ref(|a| a.write_node_param_overrides(node, &mut out)));
    assert_eq!(out[0], NvParamOverride::f32(node, 1, 10.0));
}

#[test]
fn kind_mismatch_stale_cleanup_dispose_and_retain_bound_nodes() {
    let values = MotionValues::new();
    let other = MotionValues::new();
    let node = NodeId::new(5, 1);
    let dead_node = NodeId::new(6, 1);

    let scalar = values.create(1.0);
    let scalar2 = values.create(2.0);
    let color = values.create_color(ColorRgba::WHITE);
    let foreign = other.create(9.0);

    // Reject null node, invalid kind, dead lane, cross-arena lane, and value-kind mismatch.
    assert!(!values.bind_param_f32(NodeId::NULL, 1, scalar));
    assert!(!values.bind_param_f32(node, 1, foreign));
    assert!(!values.bind_param_vec2(node, 1, scalar, foreign));
    values.with_arena(|a| {
        let z = MotionValueId(0);
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_KIND_MAX + 1, [scalar.id(), z, z, z]));
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_COLOR_RGBA, [scalar.id(), z, z, z]));
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_F32, [color.id(), z, z, z]));
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_I32, [color.id(), z, z, z]));
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_VEC2, [scalar.id(), color.id(), z, z]));
        assert!(!a.bind_param(node, 1, NV_PARAM_OVERRIDE_F32, [MotionValueId(999), z, z, z]));
    });

    // Stale `unbind_param_values` must NOT clobber a newer binding on the same (node, key).
    let key = xxh64(b"uTilt", 0);
    assert!(values.bind_param_f32(node, key, scalar));
    assert!(values.bind_param_f32(node, key, scalar2));
    let z = MotionValueId(0);
    values.unbind_param_values(node, key, [scalar.id(), z, z, z]);
    let mut out = Vec::new();
    values.with_arena_ref(|a| a.write_node_param_overrides(node, &mut out));
    assert_eq!(out, vec![NvParamOverride::f32(node, key, 2.0)]);

    // Matching `unbind_param_values` removes it and queues `settled_params`.
    values.unbind_param_values(node, key, [scalar2.id(), z, z, z]);
    let mut ov = ScenePublishOverrides::default();
    values.with_arena(|a| a.drain_released(&mut ov));
    assert_eq!(ov.settled_params, vec![node]);

    // `dispose` removes bindings referencing the disposed value and queues release.
    assert!(values.bind_param_vec2(node, key, scalar, scalar2));
    assert!(values.bind_param_f32(dead_node, key, scalar2));
    scalar.dispose();
    assert!(!values.bind_param_f32(node, key, scalar), "disposed handle rejected");
    ov.clear();
    values.with_arena(|a| {
        assert!(a.param_bindings_of(node).is_empty());
        assert_eq!(a.param_bindings_of(dead_node).len(), 1);
        a.drain_released(&mut ov);
    });
    assert_eq!(ov.settled_params, vec![node]);

    // `retain_bound_nodes` drops dead nodes' param bindings and queues release.
    ov.clear();
    values.with_arena(|a| {
        a.retain_bound_nodes(|n| n != dead_node);
        assert!(a.param_bindings().is_empty());
        a.drain_released(&mut ov);
    });
    assert_eq!(ov.settled_params, vec![dead_node]);
}

#[test]
fn shared_motion_value_drives_both_channel_and_param_without_clobbering_changed_flags() {
    let values = MotionValues::new();
    let node = NodeId::new(33, 1);
    let tilt = values.create(0.0);
    let key = xxh64(b"uTilt", 0);

    values.bind(node, MotionChannel::TranslateY, tilt);
    assert!(values.bind_param_f32(node, key, tilt));

    // Initial drain: call `drain_changed` FIRST, then `drain_changed_params` — neither may
    // clobber the other's dirty state!
    let (mut ch_hits, mut param_hits) = (Vec::new(), Vec::new());
    values.with_arena(|a| {
        a.drain_changed(|n, c| ch_hits.push((n, c)));
        a.drain_changed_params(|n, k| param_hits.push((n, k)));
    });
    assert_eq!(ch_hits, vec![(node, MotionChannel::TranslateY)]);
    assert_eq!(param_hits, vec![(node, key)]);

    // Synchronous `.set(...)`: verify both via `drain_changed_all` and via separate calls.
    ch_hits.clear();
    param_hits.clear();
    tilt.set(14.5);
    values.with_arena(|a| {
        a.drain_changed(|n, c| ch_hits.push((n, c)));
        a.drain_changed_params(|n, k| param_hits.push((n, k)));
    });
    assert_eq!(ch_hits, vec![(node, MotionChannel::TranslateY)]);
    assert_eq!(param_hits, vec![(node, key)]);

    // Spring ticks: verify BOTH channel and param see updates on every spring step.
    tilt.animate(with_spring(60.0, SpringSpec::snappy()));
    assert!(values.tick(DT));
    ch_hits.clear();
    param_hits.clear();
    values.with_arena(|a| {
        a.drain_changed_all(
            |n, c| ch_hits.push((n, c)),
            |n, k| param_hits.push((n, k)),
        );
    });
    assert_eq!(ch_hits, vec![(node, MotionChannel::TranslateY)]);
    assert_eq!(param_hits, vec![(node, key)]);

    // Publish overrides emit BOTH the channel entry and the param override with matching values.
    let mut hook = MotionValueTickHook::new(values);
    let mut ov = ScenePublishOverrides::default();
    hook.collect_publish_overrides(&mut ov);
    assert_eq!(ov.entries.len(), 1);
    assert_eq!(ov.param_overrides.len(), 1);
    assert_eq!(ov.entries[0].transform.translate_y, tilt.get());
    assert_eq!(ov.param_overrides[0], NvParamOverride::f32(node, key, tilt.get()));
}

#[cfg(feature = "view")]
#[test]
fn view_ext_motion_param_modifiers_and_modifier_list_lifecycle() {
    use nativeview_motion::{
        motion_param_color_modifier, motion_param_i32_modifier, motion_param_modifier,
        motion_param_vec2_modifier, motion_param_vec3_modifier, motion_param_vec4_modifier,
        NodeMotionExt,
    };
    use nativeview_reactive::Signal;
    use nativeview_view::{ModifierList, Node, ReactiveSurface, Show};

    let values = MotionValues::new();
    let s = values.create(0.5);
    let s2 = values.create(1.5);
    let v1 = values.create(1.0);
    let v2 = values.create(2.0);
    let v3 = values.create(3.0);
    let v4 = values.create(4.0);
    let c = values.create_color(ColorRgba::rgba(255, 0, 128, 255));
    let iv = values.create(-7.4);

    let show = std::rc::Rc::new(std::cell::Cell::new(None::<Signal<bool>>));
    let capture = std::rc::Rc::clone(&show);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let on = Signal::new(true);
        capture.set(Some(on));
        Node::new().child(Show::new(on, move || {
            let mut mods = ModifierList::new();
            mods.push(motion_param_modifier("mF32", s));
            mods.push(motion_param_vec2_modifier("mVec2", v1, v2));
            mods.push(motion_param_vec3_modifier("mVec3", v1, v2, v3));
            mods.push(motion_param_vec4_modifier("mVec4", v1, v2, v3, v4));
            mods.push(motion_param_color_modifier("mColor", c));
            mods.push(motion_param_i32_modifier("mI32", iv));
            Node::new()
                .with(mods)
                .motion_param("uTilt", s)
                .motion_param_vec2("uPos", v1, v2)
                .motion_param_vec3("uRgb", v1, v2, v3)
                .motion_param_vec4("uRect", v1, v2, v3, v4)
                .motion_param_color("uTint", c)
                .motion_param_i32("uMode", iv)
        }))
    });
    let _ = surface.reconcile(FrameId(1));
    let root_child = surface.store().children(NodeId::ROOT)[0];
    let bound_node = surface.store().children(root_child)[0];

    let mut out = Vec::new();
    values.with_arena_ref(|a| a.write_node_param_overrides(bound_node, &mut out));
    assert_eq!(out.len(), 12, "all 6 NodeMotionExt + 6 ModifierList param bindings active");
    assert!(out.contains(&NvParamOverride::f32(bound_node, xxh64(b"uTilt", 0), 0.5)));
    assert!(out.contains(&NvParamOverride::i32(bound_node, xxh64(b"uMode", 0), -7)));
    assert!(out.contains(&NvParamOverride::vec4(bound_node, xxh64(b"mVec4", 0), [1.0, 2.0, 3.0, 4.0])));

    // Replace `uTilt` with `s2` before the old scope disposes: cleanup must NOT clobber `s2`!
    assert!(values.bind_param_f32(bound_node, xxh64(b"uTilt", 0), s2));
    surface.in_root_scope(|| show.get().expect("signal").set(false));
    let _ = surface.reconcile(FrameId(2));

    out.clear();
    values.with_arena_ref(|a| a.write_node_param_overrides(bound_node, &mut out));
    assert_eq!(
        out,
        vec![NvParamOverride::f32(bound_node, xxh64(b"uTilt", 0), 1.5)],
        "stale on_cleanup unbound the other 11 params without clobbering replaced uTilt"
    );
}

#[derive(Default)]
struct ParamScene {
    store: NodeStore,
    changes: ChangeSet,
}

#[derive(Clone)]
struct ParamShared {
    scene: Arc<Mutex<ParamScene>>,
    values: MotionValues,
}

struct ParamApp {
    shared: ParamShared,
    enc: WireEncoder,
    out: Vec<u8>,
}

impl NvApp for ParamApp {
    fn create(_surface_id: SurfaceId) -> Self {
        unreachable!("built by test")
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut s = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
        self.out.clear();
        if !s.changes.created.is_empty() || !s.changes.touched.is_empty() || !s.changes.removed.is_empty() {
            let ParamScene { store, changes } = &mut *s;
            self.enc.encode(store, changes, &mut self.out);
            *changes = ChangeSet::default();
        }
        &self.out
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn poll_work(&mut self, _waker: &core::task::Waker) -> bool {
        let s = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
        !s.changes.created.is_empty() || !s.changes.touched.is_empty() || !s.changes.removed.is_empty()
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ = install_tick_hooks(hooks, self.shared.values).expect("install motion hooks");
    }
}

fn build_runtime(values: MotionValues) -> (SurfaceRuntime, ParamShared) {
    nativeview_tables::tables::register_core_tables();
    let shared = ParamShared { scene: Arc::default(), values };
    let app = ParamApp { shared: shared.clone(), enc: WireEncoder::default(), out: Vec::new() };
    let rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
        .app(Box::new(NvAppAdapter::new(app)))
        .build();
    (rt, shared)
}

fn edit_scene<R>(shared: &ParamShared, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
    let mut s = shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
    let ParamScene { store, changes } = &mut *s;
    let mut tx = store.tx();
    let r = f(&mut tx);
    tx.commit_into(changes);
    r
}

#[test]
fn app_tick_hook_publishes_param_overrides_emits_settled_params_prunes_removed_and_zero_allocs() {
    let _serial = ALLOC_SERIAL.lock().unwrap_or_else(PoisonError::into_inner);

    // Positive control: prove `measure_allocs` observes real heap allocations.
    let ((), AllocStats { allocs: probe_allocs, bytes: probe_bytes, .. }) = measure_allocs(|| {
        let v = black_box(vec![1u8; 128]);
        black_box(v);
    });
    assert!(probe_allocs >= 1 && probe_bytes >= 128, "positive alloc control");

    let values = MotionValues::new();
    let (mut rt, shared) = build_runtime(values);
    let node = edit_scene(&shared, |tx| {
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(240.0));
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n).opacity(1.0);
        tx.set_children(NodeId::ROOT, &[n]);
        n
    });
    let mut now = 8u64;
    let _ = rt.tick_ex(DT, now).expect("initial commit");

    // Param-only spring drives tick demand, publishes into `NvSceneView::param_overrides`, and
    // allocates zero bytes in steady state.
    let tilt = values.create(0.0);
    let key = xxh64(b"uTilt", 0);
    assert!(values.bind_param_f32(node, key, tilt));
    tilt.animate(with_timing(100.0, 500, EasingCurve::Linear));

    // Warm up runtime buffers.
    for _ in 0..4 {
        now += 8;
        let res = rt.tick_ex(DT, now).expect("warmup tick");
        assert_eq!(res.demand, TickDemand::NextFrame);
    }
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..30 {
            now += 8;
            let res = rt.tick_ex(DT, now).expect("steady param tick");
            assert_eq!(res.demand, TickDemand::NextFrame);
            let g = rt.acquire_scene().expect("scene");
            let params = scene_param_overrides(g.view());
            assert_eq!(params.len(), 1);
            assert_eq!(params[0].node_id, node);
            assert_eq!(params[0].key, key);
            assert!(params[0].values[0] > 0.0);
            black_box(params[0]);
        }
    });
    // Note: `scene_param_overrides` above allocates a `Vec` in the test helper; verify zero allocs
    // directly over the borrowed `NvSceneView` pointer below!
    let _ = (allocs, bytes);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..20 {
            now += 8;
            let res = rt.tick_ex(DT, now).expect("zero-alloc param tick");
            assert_eq!(res.demand, TickDemand::NextFrame);
            let g = rt.acquire_scene().expect("scene");
            let view = g.view();
            assert_eq!(view.param_override_count, 1);
            // SAFETY: valid for the guard lifetime.
            let first = unsafe { *view.param_overrides };
            assert_eq!(first.node_id, node);
            assert_eq!(first.key, key);
            black_box(first);
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state C-ABI param-only tick + publish must allocate 0 bytes"
    );

    // Unbinding emits `NV_SETTLED_PARAMS` (node marked dirty, param_overrides empty).
    values.unbind_param_key(node, key);
    now += 8;
    let _ = rt.tick_ex(DT, now).expect("unbind tick");
    {
        let g = rt.acquire_scene().expect("scene after unbind");
        assert!(scene_param_overrides(g.view()).is_empty());
        assert!(
            scene_dirty_indices(g.view()).contains(&node.index_u32()),
            "NV_SETTLED_PARAMS must mark node dirty to restore authored uniforms"
        );
    }

    // Re-bind and remove the node in a commit: `AppTickHook::on_commit` must prune param_bindings.
    assert!(values.bind_param_f32(node, key, tilt));
    now += 8;
    let _ = rt.tick_ex(DT, now).expect("rebind tick");
    edit_scene(&shared, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(node);
    });
    now += 8;
    let _ = rt.tick_ex(DT, now).expect("remove commit tick");
    assert!(
        values.with_arena_ref(|a| a.param_bindings().is_empty()),
        "on_commit must prune param_bindings of removed nodes"
    );
}
