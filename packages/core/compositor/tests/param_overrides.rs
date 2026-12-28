//! Compositor tests for [`CompositorFrameHookList`] and [`AppTickHooksCompositorHook`]
//! [`NvParamOverride`] plumbing (multi-hook merge, no full-sync on param-only frames, settle).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NodeId, NvParamOverride, NV_SETTLED_PARAMS};
use nativeview_compositor::{
    AppTickHooksCompositorHook, CompositorFrameHook, CompositorFrameHookList, TargetsOf,
};
use nativeview_engine::app::tick_hooks::tick_hook_vtable;
use nativeview_engine::ext::frame::{TickDemand, TickPriority};
use nativeview_engine::{
    AppTickHook, CAbiTickHook, ParamOverrideSink, PublishOverrideSink, SharedTickHooks,
};
use nativeview_store::{ChangeSet, NodeStore};

struct StaticParamHook<const ID: u8> {
    params: Vec<NvParamOverride>,
    dirty: Vec<NodeId>,
}

impl<const ID: u8> CompositorFrameHook for StaticParamHook<ID> {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool { false }
    fn advance_collecting(
        &mut self,
        _: f32,
        _: &mut Vec<NodeId>,
        _: &mut Vec<NodeId>,
    ) -> bool {
        !self.dirty.is_empty()
    }
    fn needs_next_frame(&self) -> bool { false }
    fn set_reduce_animations(&mut self, _: bool) -> bool { false }
    fn has_param_overrides(&self) -> bool { !self.params.is_empty() }
    fn param_overrides(&self, node: NodeId) -> &[NvParamOverride] {
        nativeview_engine::param_overrides_slice_of(&self.params, node)
    }
    fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.extend_from_slice(&self.params);
    }
    fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.extend(self.dirty.drain(..));
    }
    fn reset(&mut self) {
        self.params.clear();
        self.dirty.clear();
    }
}

#[test]
fn hook_list_merges_params_and_param_only_dirty_avoids_full_sync() {
    let n1 = NodeId::new(1, 1);
    let n2 = NodeId::new(2, 1);
    let mut hooks = CompositorFrameHookList::default();
    hooks.register(StaticParamHook::<1> {
        params: vec![
            NvParamOverride::f32(n1, 10, 1.0),
            NvParamOverride::f32(n2, 20, 2.0),
        ],
        dirty: vec![n1],
    });
    hooks.register(StaticParamHook::<2> {
        params: vec![NvParamOverride::f32(n1, 10, 9.5)],
        dirty: vec![],
    });

    assert!(hooks.has_param_overrides());
    let mut all = Vec::new();
    hooks.collect_all_param_overrides(&mut all);
    assert_eq!(
        all,
        vec![
            NvParamOverride::f32(n1, 10, 9.5),
            NvParamOverride::f32(n2, 20, 2.0),
        ]
    );

    let (mut comp, mut paint, mut rect, mut param) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (changed, needs_full) =
        hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(changed, "param-only dirty must report changed=true");
    assert!(!needs_full, "param-only dirty must NOT trigger needs_full_sync");
    assert!(comp.is_empty() && paint.is_empty() && rect.is_empty());
    assert_eq!(param, vec![n1]);
}

#[test]
fn app_tick_hooks_compositor_hook_diffs_and_settles_param_overrides() {
    struct SharedParamAppHook {
        node: NodeId,
        val: Arc<Mutex<Option<f32>>>,
        dirty: Arc<AtomicBool>,
    }

    impl AppTickHook for SharedParamAppHook {
        const PRIORITY: TickPriority = TickPriority::MOTION;
        fn demand(&self) -> TickDemand {
            if self.dirty.load(Ordering::Relaxed) {
                TickDemand::NextFrame
            } else {
                TickDemand::Idle
            }
        }
        fn tick(&mut self, _: f32, _: u64) -> TickDemand { self.demand() }
        fn has_publish_overrides(&self) -> bool {
            self.val.lock().unwrap().is_some() || self.dirty.load(Ordering::Relaxed)
        }
        fn take_publish_dirty(&mut self) -> bool {
            self.dirty.swap(false, Ordering::AcqRel)
        }
        fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
            if self.val.lock().unwrap().is_none() {
                out.settled(self.node, NV_SETTLED_PARAMS);
            }
        }
        fn collect_param_overrides(&mut self, out: &mut ParamOverrideSink<'_>) {
            if let Some(v) = *self.val.lock().unwrap() {
                out.push(NvParamOverride::f32(self.node, 77, v));
            }
        }
    }

    let node = NodeId::new(3, 1);
    let val = Arc::new(Mutex::new(Some(1.25f32)));
    let dirty = Arc::new(AtomicBool::new(true));
    let shared = SharedTickHooks::new();
    let vtable = tick_hook_vtable::<SharedParamAppHook>();
    let ctx = Box::into_raw(Box::new(SharedParamAppHook {
        node,
        val: Arc::clone(&val),
        dirty: Arc::clone(&dirty),
    }))
    .cast();
    // SAFETY: `vtable` matches `SharedParamAppHook` and `ctx` comes from `Box::into_raw`.
    let mut c_hook = unsafe { CAbiTickHook::new(vtable, ctx) };
    c_hook.arm_ownership();
    shared.with_registry(|reg| {
        let _ = reg.push(Box::new(c_hook));
    });

    let mut hooks = CompositorFrameHookList::default();
    hooks.register(AppTickHooksCompositorHook::new(shared));

    let (mut comp, mut paint, mut rect, mut param) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (changed, needs_full) =
        hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(changed && !needs_full);
    assert_eq!(param, vec![node]);
    assert_eq!(hooks.param_overrides(node), &[NvParamOverride::f32(node, 77, 1.25)]);

    // Resting frame: no dirty nodes!
    param.clear();
    let (changed2, needs_full2) =
        hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(!changed2 && !needs_full2);
    assert!(param.is_empty());

    // Settle/unbind: clears override and marks node param-dirty once.
    *val.lock().unwrap() = None;
    dirty.store(true, Ordering::Release);
    let (changed3, needs_full3) =
        hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(changed3 && !needs_full3);
    assert_eq!(param, vec![node]);
    assert!(!hooks.has_param_overrides());
    assert!(hooks.param_overrides(node).is_empty());
}
