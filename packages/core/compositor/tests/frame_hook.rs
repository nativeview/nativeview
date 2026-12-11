//! Integration tests for [`CompositorFrameHookList`] registration and DevTools reporting.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_compositor::{CompositorFrameHook, CompositorFrameHookList, TargetsOf};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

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
            node_id: 7,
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

    let (mut comp, mut paint, mut rect) = (Vec::new(), Vec::new(), Vec::new());
    let (changed, _) = hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect);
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
    assert_eq!(active[0].node_id, 7);
    assert_eq!(active[0].label, "hook_a.opacity");
}
