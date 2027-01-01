//! Integration tests for [`CompositorFrameHookList`] registration and DevTools reporting.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, NvLayoutRect};
use nativeview_compositor::{
    AppTickHooksCompositorHook, CompositorFrameHook, CompositorFrameHookList, NodeTargets,
    TargetsOf,
};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::{
    FrameTickHook, NodePublishOverride, ScenePublishOverrides, SharedTickHooks, SlotWaker,
    TickDemand, OVERRIDE_BACKGROUND, OVERRIDE_CLIP_RECT, OVERRIDE_OPACITY, OVERRIDE_RECT,
    OVERRIDE_TOP_LAYER_PROMOTE, OVERRIDE_TRANSLATE_X,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

struct HookA(Arc<AtomicUsize>);
impl CompositorFrameHook for HookA {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed);
        true
    }
    fn needs_next_frame(&self) -> bool {
        false
    }
    fn set_reduce_animations(&mut self, _: bool) -> bool {
        false
    }
    fn reset(&mut self) {}

    #[cfg(feature = "devtools")]
    fn collect_active_animations(
        &self,
        out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
    ) {
        out.push(nativeview_engine::devtools::ActiveAnimationInfo {
            node_id: NodeId::from_raw_or_null(7),
            label: "hook_a.opacity".to_owned(),
            progress: 0.5,
            current_value: 0.5,
            target_value: 1.0,
            settled: false,
        });
    }
}

struct HookB(Arc<AtomicUsize>);
impl CompositorFrameHook for HookB {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed);
        true
    }
    fn needs_next_frame(&self) -> bool {
        false
    }
    fn set_reduce_animations(&mut self, _: bool) -> bool {
        false
    }
    fn reset(&mut self) {}
}

#[test]
fn register_deduplicates_by_type_id_replacing_existing_hook() {
    let mut hooks = CompositorFrameHookList::default();
    let first_a = Arc::new(AtomicUsize::new(0));
    let second_a = Arc::new(AtomicUsize::new(0));
    let b_count = Arc::new(AtomicUsize::new(0));

    hooks.register(HookA(Arc::clone(&first_a)));
    hooks.register(HookA(Arc::clone(&second_a)));
    assert_eq!(hooks.len(), 1, "re-registering HookA must replace in-place");

    hooks.register(HookB(Arc::clone(&b_count)));
    assert_eq!(hooks.len(), 2, "distinct hook type must coexist");

    let (mut comp, mut paint, mut rect, mut param) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (changed, _) = hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect, &mut param);
    assert!(changed);
    assert_eq!(first_a.load(Ordering::Relaxed), 0, "replaced hook must not run");
    assert_eq!(second_a.load(Ordering::Relaxed), 1, "replacement hook must run once");
    assert_eq!(b_count.load(Ordering::Relaxed), 1, "distinct hook must run once");
}

#[cfg(feature = "devtools")]
#[test]
fn collect_active_animations_aggregates_registered_hooks() {
    let mut hooks = CompositorFrameHookList::default();
    hooks.register(HookA(Arc::new(AtomicUsize::new(0))));
    hooks.register(HookB(Arc::new(AtomicUsize::new(0))));
    let active = hooks.collect_active_animations();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].node_id.raw(), 7);
    assert_eq!(active[0].label, "hook_a.opacity");
}

struct SharedMotionState {
    node: NodeId,
    tx: std::sync::Mutex<f32>,
    active: AtomicBool,
    settled: AtomicBool,
    waker: std::sync::Mutex<Option<SlotWaker>>,
}

struct MockMotionTickHook(Arc<SharedMotionState>);

impl FrameTickHook for MockMotionTickHook {
    fn demand(&self) -> TickDemand {
        if self.0.active.load(Ordering::Relaxed) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn bind_waker(&mut self, waker: SlotWaker) {
        *self.0.waker.lock().expect("lock waker") = Some(waker);
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, dt_s: f32, _now_ms: u64) -> TickDemand {
        let mut x = self.0.tx.lock().expect("lock tx");
        *x += dt_s * 100.0;
        if *x >= 56.0 {
            *x = 56.0;
            self.0.active.store(false, Ordering::Relaxed);
            self.0.settled.store(true, Ordering::Relaxed);
            TickDemand::Idle
        } else {
            TickDemand::NextFrame
        }
    }

    fn has_publish_overrides(&self) -> bool {
        !self.0.settled.load(Ordering::Relaxed)
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        if self.0.settled.load(Ordering::Relaxed) {
            out.settled_transform.push(self.0.node);
            return;
        }
        let mut ov = NodePublishOverride::new(self.0.node);
        ov.mask = OVERRIDE_TRANSLATE_X
            | OVERRIDE_OPACITY
            | OVERRIDE_BACKGROUND
            | OVERRIDE_RECT
            | OVERRIDE_CLIP_RECT
            | OVERRIDE_TOP_LAYER_PROMOTE;
        ov.transform.translate_x = *self.0.tx.lock().expect("lock tx");
        ov.opacity = 0.75;
        ov.background = ColorRgba::rgb(10, 20, 30);
        ov.rect = NvLayoutRect { x: 1.0, y: 2.0, width: 30.0, height: 40.0 };
        ov.clip_rect = NvLayoutRect { x: 0.0, y: 0.0, width: 15.0, height: 20.0 };
        ov.clip_radius = 4.0;
        out.entries.push(ov);
    }
}

#[test]
fn app_tick_hooks_compositor_hook_drives_initial_overrides_ticks_and_zero_allocs() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.commit_into(&mut changes);
        n
    };
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let shared = SharedTickHooks::with_on_wake(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));
    let state = Arc::new(SharedMotionState {
        node,
        tx: std::sync::Mutex::new(-56.0),
        active: AtomicBool::new(false),
        settled: AtomicBool::new(false),
        waker: std::sync::Mutex::new(None),
    });
    shared.with_registry(|reg| {
        let _ = reg.push(Box::new(MockMotionTickHook(Arc::clone(&state))));
    });

    let mut hook = AppTickHooksCompositorHook::new(shared.clone());
    let targets = |_id: NodeId| NodeTargets {
        visual: VisualSnapshot::default(),
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };

    // Frame 0: initial static MotionValue (-56.0) must be active right after after_commit even when Idle!
    hook.after_commit(&store, &changes, &targets);
    let tf = hook.resolve_transform(node, None).expect("initial translate_x override");
    assert!((tf.translate_x - (-56.0)).abs() < 1e-4, "expected -56.0, got {}", tf.translate_x);
    let mut vis = VisualSnapshot::default();
    hook.apply_visual(node, &mut vis);
    assert!((vis.opacity - 0.75).abs() < 1e-4);
    assert_eq!(vis.background, ColorRgba::rgb(10, 20, 30));
    assert!(hook.has_rect_overrides());
    assert!(hook.is_top_layer_promoted(node));
    assert!(hook.promoted_rect(node).is_some());
    assert!(hook.resolve_clip_rect(node).is_some());
    assert!(!hook.needs_next_frame(), "idle hook must not request next frame");

    // Wake via SlotWaker -> host on_wake fires AND needs_next_frame becomes true.
    state.active.store(true, Ordering::Relaxed);
    state.waker.lock().unwrap().as_ref().unwrap().wake();
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(hook.needs_next_frame());

    // Warm up one tick so scratch buffers have capacity.
    let mut comp = Vec::with_capacity(8);
    let mut paint = Vec::with_capacity(8);
    assert!(hook.advance_collecting(0.1, &mut comp, &mut paint));
    assert!(comp.contains(&node));
    let tf1 = hook.resolve_transform(node, None).unwrap();
    assert!((tf1.translate_x - (-46.0)).abs() < 1e-4);

    // Steady-state tick + paint queries must perform 0 heap allocations.
    comp.clear();
    paint.clear();
    let ((), allocs) = count_allocs(|| {
        assert!(hook.advance_collecting(0.1, &mut comp, &mut paint));
        let tf2 = hook.resolve_transform(node, None).unwrap();
        assert!((tf2.translate_x - (-36.0)).abs() < 1e-4);
        let mut v = VisualSnapshot::default();
        hook.apply_visual(node, &mut v);
    });
    assert_eq!(allocs, 0, "steady-state AppTickHooksCompositorHook tick + queries must allocate 0 bytes");

    // Step to settle: override clears and node is reported dirty.
    comp.clear();
    paint.clear();
    assert!(hook.advance_collecting(1.0, &mut comp, &mut paint));
    assert!(comp.contains(&node));
    assert!(hook.resolve_transform(node, None).is_none());
    assert!(!hook.needs_next_frame());
}

#[test]
fn app_tick_hooks_compositor_hook_remembers_reduced_motion_for_late_hooks() {
    struct ReducedSpy(Arc<AtomicBool>);
    impl FrameTickHook for ReducedSpy {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _tx: &mut nativeview_store::Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
            self.0.store(reduced, Ordering::SeqCst);
            TickDemand::Idle
        }
    }

    let shared = SharedTickHooks::new();
    let mut hook = AppTickHooksCompositorHook::new(shared.clone());
    assert!(!hook.set_reduce_animations(true), "no hooks yet: no overrides dirtied");

    let seen = Arc::new(AtomicBool::new(false));
    shared.with_registry(|reg| {
        let _ = reg.push(Box::new(ReducedSpy(Arc::clone(&seen))));
    });
    assert!(seen.load(Ordering::SeqCst), "hook registered after set_reduce_animations must inherit true");
}
