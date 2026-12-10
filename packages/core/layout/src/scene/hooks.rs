//! The scene's leaf extension registries: intrinsic [`LeafMeasureHook`]s (mirrored into the
//! layout engine across swaps), [`DragPayloadContributor`]s and [`LeafHitTestHook`]s.

use std::sync::Arc;

use nativeview_abi::DragPayload;
use nativeview_engine::drag::{DragPayloadContributor, DragPayloadRegistry};
use nativeview_store::{NodeId, NodeStore, TableSet, TableSlot};

use super::LaidOutScene;
use crate::{LeafHitOutcome, LeafHitTestContext, LeafHitTestHook, LeafMeasureHook, StoreLayoutEngine};

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Registers an intrinsic [`LeafMeasureHook`] for `slot` (mirrored across engine swaps).
    pub fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        self.measure_hooks.register(slot, Arc::clone(&hook), TableSet::EMPTY);
        self.layout.register_measure_hook(slot, hook)
    }

    /// Removes any [`LeafMeasureHook`] registered at `slot`, returning `true` when removed.
    pub fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        let removed_mirror = self.measure_hooks.unregister(slot).is_some();
        let removed_layout = self.layout.unregister_measure_hook(slot);
        removed_mirror || removed_layout
    }

    /// Registers a [`DragPayloadContributor`] for nodes carrying `slot`, returning `true` when
    /// an existing contributor at `slot` was replaced.
    pub fn register_drag_contributor(
        &mut self,
        slot: TableSlot,
        contributor: Arc<dyn DragPayloadContributor>,
    ) -> bool {
        self.drag_contributors.register(slot, contributor)
    }

    /// Removes any [`DragPayloadContributor`] registered at `slot`, returning `true` if removed.
    pub fn unregister_drag_contributor(&mut self, slot: TableSlot) -> bool {
        self.drag_contributors.unregister(slot)
    }

    /// Borrows this scene's [`DragPayloadRegistry`].
    #[inline]
    pub fn drag_contributors(&self) -> &DragPayloadRegistry {
        &self.drag_contributors
    }

    /// Resolves an internal drag-start [`DragPayload`] for `node` via registered
    /// [`DragPayloadContributor`]s (explicit non-empty `explicit_data` takes precedence).
    #[inline]
    pub fn resolve_internal_drag_payload(
        &self,
        store: &NodeStore,
        node: NodeId,
        explicit_mime: &str,
        explicit_data: &str,
    ) -> DragPayload {
        self.drag_contributors
            .resolve_internal_payload(store, node, explicit_mime, explicit_data)
    }

    /// Registers a [`LeafHitTestHook`] for nodes carrying `slot`, returning `true` when an
    /// existing hook at `slot` was replaced.
    pub fn register_hit_test_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafHitTestHook>,
    ) -> bool {
        self.hit_test_hooks.register(slot, hook, TableSet::EMPTY)
    }

    /// Removes any [`LeafHitTestHook`] registered at `slot`, returning `true` if one was removed.
    pub fn unregister_hit_test_hook(&mut self, slot: TableSlot) -> bool {
        self.hit_test_hooks.unregister(slot).is_some()
    }

    /// Returns `true` when a [`LeafHitTestHook`] is registered at `slot`.
    #[inline]
    pub fn has_hit_test_hook(&self, slot: TableSlot) -> bool {
        self.hit_test_hooks.get(slot).is_some()
    }

    /// Returns `true` when any registered [`LeafHitTestHook`] matching `node` reports Step 7
    /// foreground content (1-bit fast path when empty).
    #[inline]
    pub fn has_leaf_foreground(&self, store: &NodeStore, node: NodeId) -> bool {
        if self.hit_test_hooks.is_empty() {
            return false;
        }
        let mask = store.node_tables(node).raw();
        self.hit_test_hooks
            .any_in_mask(mask, |h| h.has_foreground(store, node))
    }

    /// Evaluates registered [`LeafHitTestHook::hit_test`] hooks for `node` at node-local
    /// `(local_x, local_y)` inside `(width, height)`. Empty registry exits in 1 branch with
    /// zero allocations and returns `true` (standard border-box hit).
    #[inline]
    pub fn leaf_hit_test(
        &self,
        store: &NodeStore,
        node: NodeId,
        local_x: f32,
        local_y: f32,
        width: f32,
        height: f32,
    ) -> bool {
        if self.hit_test_hooks.is_empty() {
            return true;
        }
        let mask = store.node_tables(node).raw();
        if (mask & self.hit_test_hooks.registered_mask()) == 0 {
            return true;
        }
        let ctx = LeafHitTestContext {
            store,
            node,
            local_x,
            local_y,
            width,
            height,
        };
        self.hit_test_hooks
            .find_map_in_mask(mask, |h| match h.hit_test(&ctx) {
                LeafHitOutcome::Defer => None,
                LeafHitOutcome::Hit => Some(true),
                LeafHitOutcome::Miss => Some(false),
            })
            .unwrap_or(true)
    }
}
