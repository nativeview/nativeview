//! Unit, concurrency, C-ABI, and `CountingAlloc` zero-allocation tests for
//! [`ParamOverrideStore`], [`ScenePublishOverrides`] param overrides, and `AppTickHook` plumbing.

use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    NodeId, NvParamOverride, NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32,
    NV_PARAM_OVERRIDE_I32, NV_PARAM_OVERRIDE_KIND_MAX, NV_PARAM_OVERRIDE_VEC2,
    NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4, NV_SETTLED_PARAMS,
};
use nativeview_engine::app::tick_hooks::tick_hook_vtable;
use nativeview_engine::ext::frame::{FrameTickRegistry, TickDemand, TickPriority};
use nativeview_engine::{
    diff_param_overrides, finalize_param_overrides_vec, param_overrides_slice_of, AppTickHook,
    CAbiTickHook, ParamOverrideSink, ParamOverrideStore, PublishOverrideSink,
    ScenePublishOverrides,
};
use nativeview_test_support::count_allocs;

#[test]
fn param_override_store_samplers_dedup_reentrant_wake_and_zero_alloc() {
    let store = Arc::new(ParamOverrideStore::new());
    assert!(!store.has_samplers());

    let n1 = NodeId::new(1, 1);
    let n2 = NodeId::new(2, 1);

    // Sampler 1 emits keys 20, 10, plus a null node and invalid kind that must be filtered.
    store.register_sampler(
        1,
        Arc::new(move |_node, out| {
            out.push(NvParamOverride::f32(n2, 20, 1.0));
            out.push(NvParamOverride::f32(n1, 10, 2.0));
            out.push(NvParamOverride::f32(NodeId::NULL, 99, 3.0));
            out.push(NvParamOverride {
                kind: NV_PARAM_OVERRIDE_KIND_MAX + 1,
                ..NvParamOverride::f32(n1, 88, 4.0)
            });
            false
        }),
    );
    assert!(store.has_samplers());

    // Sampler 2 overrides (n1, 10) -> last writer must win!
    store.register_sampler(
        2,
        Arc::new(move |_node, out| {
            out.push(NvParamOverride::f32(n1, 10, 42.5));
            out.push(NvParamOverride::color_rgba(n1, 5, [-1.0, 0.5, 2.0, f32::NAN]));
            true
        }),
    );

    let mut buf = Vec::with_capacity(16);
    assert!(store.sample_into(n1, &mut buf));
    assert_eq!(buf.len(), 3);
    assert_eq!((buf[0].node_id, buf[0].key, buf[0].values), (n1, 5, [0.0, 0.5, 1.0, 0.0]));
    assert_eq!((buf[1].node_id, buf[1].key, buf[1].values[0]), (n1, 10, 42.5));
    assert_eq!((buf[2].node_id, buf[2].key, buf[2].values[0]), (n2, 20, 1.0));

    // Re-entrant `sample_into` and `subscribe_wake` inside `notify_changed` must NEVER deadlock.
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let store_for_wake = Arc::clone(&store);
    let hits_for_wake = Arc::clone(&wake_hits);
    let wake_id = store.subscribe_wake(Arc::new(move || {
        hits_for_wake.fetch_add(1, Ordering::Relaxed);
        let mut inner = Vec::with_capacity(8);
        assert!(store_for_wake.sample_into(n1, &mut inner));
        assert_eq!(inner.len(), 3);
    }));
    store.notify_changed();
    assert_eq!(wake_hits.load(Ordering::Relaxed), 1);

    store.unsubscribe_wake(wake_id);
    store.notify_changed();
    assert_eq!(wake_hits.load(Ordering::Relaxed), 1);

    // Positive control + 0-alloc steady-state `sample_into`.
    let (_, probe) = count_allocs(|| black_box(Box::new(123u64)));
    assert!(probe >= 1, "CountingAlloc positive probe must observe allocation");

    let (anim, allocs) = count_allocs(|| store.sample_into(n1, &mut buf));
    assert!(anim);
    assert_eq!(buf.len(), 3);
    assert_eq!(allocs, 0, "steady-state sample_into must allocate 0 times");

    // Unregistering all samplers drops lock-free `has_samplers` back to false.
    store.unregister_sampler(1);
    assert!(store.has_samplers());
    store.unregister_sampler(2);
    assert!(!store.has_samplers());
    assert!(!store.sample_into(n1, &mut buf));
    assert!(buf.is_empty());
}

#[test]
fn large_stable_in_place_sort_preserves_last_writer_with_zero_allocs() {
    let mut buf = Vec::with_capacity(128);
    // 100 entries (> INSERTION_THRESHOLD=32) with reversed keys and duplicate writers.
    for i in (0u64..50).rev() {
        let node = NodeId::new(((i % 5) + 1) as u32, 1);
        buf.push(NvParamOverride::f32(node, i, 1.0));
    }
    for i in (0u64..50).rev() {
        let node = NodeId::new(((i % 5) + 1) as u32, 1);
        buf.push(NvParamOverride::f32(node, i, 99.0 + i as f32));
    }
    let (_, allocs) = count_allocs(|| finalize_param_overrides_vec(&mut buf));
    assert_eq!(allocs, 0, "large finalize_param_overrides_vec must allocate 0 times");
    assert_eq!(buf.len(), 50);
    for w in buf.windows(2) {
        assert!((w[0].node_id.raw(), w[0].key) < (w[1].node_id.raw(), w[1].key));
    }
    for ov in &buf {
        assert_eq!(ov.values[0], 99.0 + ov.key as f32, "last writer must win for key {}", ov.key);
    }
}

#[test]
fn scene_publish_overrides_sanitization_lookup_and_c_abi_tick_hook() {
    let n1 = NodeId::new(4, 1);
    let n2 = NodeId::new(9, 1);
    let mut ovs = ScenePublishOverrides::default();

    // Sanitization across all kinds + null/invalid drops.
    ovs.push_param_override(NvParamOverride::f32(NodeId::NULL, 1, 1.0));
    ovs.push_param_override(NvParamOverride {
        kind: NV_PARAM_OVERRIDE_KIND_MAX + 1,
        ..NvParamOverride::f32(n1, 1, 1.0)
    });
    ovs.push_param_override(NvParamOverride::f32(n1, 1, -0.0));
    ovs.push_param_override(NvParamOverride::vec2(n1, 2, [f32::NAN, f32::INFINITY]));
    ovs.push_param_override(NvParamOverride::vec3(n1, 3, [1.0, f32::NEG_INFINITY, -0.0]));
    ovs.push_param_override(NvParamOverride::vec4(n1, 4, [1.0, 2.0, 3.0, 4.0]));
    ovs.push_param_override(NvParamOverride::color_rgba(n1, 5, [-0.5, 0.25, 1.5, f32::NAN]));
    // I32 with -1 (0xFFFF_FFFF, which would be NaN as f32) and i32::MIN must roundtrip verbatim!
    ovs.push_param_override(NvParamOverride::i32(n2, 6, -1));
    ovs.push_param_override(NvParamOverride::i32(n2, 7, i32::MIN));
    // Duplicate (n1, 1) overwrites previous -0.0 with 7.5.
    ovs.push_param_override(NvParamOverride::f32(n1, 1, 7.5));

    assert!(!ovs.is_empty());
    assert!(!ovs.has_visual_or_layout_overrides());

    ovs.finalize_param_overrides();
    let s1 = ovs.param_overrides_of(n1);
    assert_eq!(s1.len(), 5);
    assert_eq!((s1[0].kind, s1[0].values), (NV_PARAM_OVERRIDE_F32, [7.5, 0.0, 0.0, 0.0]));
    assert_eq!((s1[1].kind, s1[1].values), (NV_PARAM_OVERRIDE_VEC2, [0.0, 0.0, 0.0, 0.0]));
    assert_eq!((s1[2].kind, s1[2].values), (NV_PARAM_OVERRIDE_VEC3, [1.0, 0.0, 0.0, 0.0]));
    assert_eq!(s1[2].values[2].to_bits(), 0.0f32.to_bits());
    assert_eq!((s1[3].kind, s1[3].values), (NV_PARAM_OVERRIDE_VEC4, [1.0, 2.0, 3.0, 4.0]));
    assert_eq!((s1[4].kind, s1[4].values), (NV_PARAM_OVERRIDE_COLOR_RGBA, [0.0, 0.25, 1.0, 0.0]));

    let s2 = ovs.param_overrides_of(n2);
    assert_eq!(s2.len(), 2);
    assert_eq!((s2[0].kind, s2[0].as_i32()), (NV_PARAM_OVERRIDE_I32, -1));
    assert_eq!((s2[1].kind, s2[1].as_i32()), (NV_PARAM_OVERRIDE_I32, i32::MIN));
    assert!(param_overrides_slice_of(&ovs.param_overrides, NodeId::new(99, 1)).is_empty());

    // Diff detects bit-exact changes, additions, removals, and settled nodes with 0 allocs warm.
    let prev = ovs.param_overrides.clone();
    let mut cur = prev.clone();
    cur[0] = NvParamOverride::i32(n1, 1, 0); // kind change on n1
    let mut dirty = Vec::with_capacity(8);
    let (_, allocs) = count_allocs(|| {
        diff_param_overrides(&prev, &cur, &[NodeId::new(15, 1)], &mut dirty);
    });
    assert_eq!(allocs, 0);
    assert_eq!(dirty, vec![n1, NodeId::new(15, 1)]);

    // C-ABI AppTickHook -> tick_hook_vtable -> CAbiTickHook roundtrip.
    struct ParamHook {
        active: Arc<AtomicBool>,
        node: NodeId,
    }
    impl AppTickHook for ParamHook {
        const PRIORITY: TickPriority = TickPriority::MOTION;
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _dt_s: f32, _now_ms: u64) -> TickDemand { TickDemand::Idle }
        fn has_publish_overrides(&self) -> bool { true }
        fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
            if !self.active.load(Ordering::Relaxed) {
                out.settled(self.node, NV_SETTLED_PARAMS);
                let mut tmp = ScenePublishOverrides::default();
                tmp.settled_params.push(NodeId::new(9, 1));
                out.drain(&mut tmp);
            }
        }
        fn collect_param_overrides(&mut self, out: &mut ParamOverrideSink<'_>) {
            if self.active.load(Ordering::Relaxed) {
                out.push(NvParamOverride::f32(self.node, 0xCAFE, 3.25));
            }
        }
    }

    let active = Arc::new(AtomicBool::new(true));
    let vtable = tick_hook_vtable::<ParamHook>();
    let ctx = Box::into_raw(Box::new(ParamHook { active: Arc::clone(&active), node: n1 })).cast();
    // SAFETY: `vtable` matches `ParamHook` and `ctx` comes from `Box::into_raw`.
    let mut hook = unsafe { CAbiTickHook::new(vtable, ctx) };
    hook.arm_ownership();

    let mut reg = FrameTickRegistry::new();
    let _ = reg.push(Box::new(hook));

    let mut out = ScenePublishOverrides::default();
    reg.collect_publish_overrides(&mut out);
    out.finalize_param_overrides();
    assert_eq!(out.param_overrides_of(n1), &[NvParamOverride::f32(n1, 0xCAFE, 3.25)]);
    assert!(out.settled_params.is_empty());

    active.store(false, Ordering::Relaxed);
    reg.collect_publish_overrides(&mut out);
    out.finalize_param_overrides();
    assert!(out.param_overrides.is_empty());
    assert_eq!(out.settled_params, vec![n1, n2]);
}
