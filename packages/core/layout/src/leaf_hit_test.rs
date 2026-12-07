//! Generic per-table leaf hit-testing extension point ([`LeafHitTestHook`]).
//!
//! Hooks are stored in a [`SlotRegistry`](nativeview_engine::ext::slot_registry::SlotRegistry) on
//! [`crate::LaidOutScene`]: an empty registry is 32 B inline and exits in 1 branch with zero heap
//! allocations (`CountingAlloc == 0`), while populated registries dispatch in O(1) via the node's
//! `TableSet` bitmask.
//!
//! Replaces backend-specific ad-hoc `has_plugin_fg` closures so CSS 2.1 Appendix E Step 7
//! foreground hit testing and custom shaped-leaf hit refinement work identically across
//! `LaidOutScene`, `SkiaBackend`, and `SurfaceRuntime`.

use std::sync::{Arc, OnceLock};

use nativeview_store::{NodeId, NodeStore};

/// Compact, zero-allocation context passed to [`LeafHitTestHook::hit_test`].
#[derive(Clone, Copy)]
pub struct LeafHitTestContext<'a> {
    /// Live `NodeStore` for reading the leaf's own word tables and resources.
    pub store: &'a NodeStore,
    /// The leaf node being hit-tested.
    pub node: NodeId,
    /// Hit point relative to the node's border-box top-left `(0..width, 0..height)`.
    pub local_x: f32,
    /// Hit point relative to the node's border-box top-left `(0..width, 0..height)`.
    pub local_y: f32,
    /// Node border-box width in logical points.
    pub width: f32,
    /// Node border-box height in logical points.
    pub height: f32,
}

/// Fine-grained local hit outcome returned by [`LeafHitTestHook::hit_test`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeafHitOutcome {
    /// Defer to the next matching hook or standard border-box hit acceptance.
    #[default]
    Defer,
    /// Accept the hit at `(local_x, local_y)`.
    Hit,
    /// Reject the hit so pointers fall through to content painted behind this node.
    Miss,
}

/// Per-[`nativeview_store::TableSlot`] leaf hit-test hook registered on
/// [`crate::LaidOutScene::register_hit_test_hook`].
pub trait LeafHitTestHook: Send + Sync {
    /// Returns `true` when `node` paints CSS Appendix E Step 7 foreground content above negative
    /// z-index stacking-context children. Defaults to `true`.
    #[inline]
    fn has_foreground(&self, _store: &NodeStore, _node: NodeId) -> bool {
        true
    }

    /// Optional fine-grained hit test in node-local logical coordinates `(0..width, 0..height)`.
    /// Defaults to [`LeafHitOutcome::Defer`] (standard border-box hit).
    #[inline]
    fn hit_test(&self, _ctx: &LeafHitTestContext<'_>) -> LeafHitOutcome {
        LeafHitOutcome::Defer
    }
}

/// Zero-sized [`LeafHitTestHook`] marking a table slot as full-box Step 7 foreground content
/// (used by foreground `SkiaTableSystem` plugins and custom foreground leaves).
#[derive(Debug, Default, Clone, Copy)]
pub struct ForegroundLeafHitHook;

impl ForegroundLeafHitHook {
    /// Returns a shared process-wide `Arc<dyn LeafHitTestHook>` with zero per-call allocation.
    #[inline]
    pub fn shared() -> Arc<dyn LeafHitTestHook> {
        static SHARED: OnceLock<Arc<dyn LeafHitTestHook>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self)))
    }
}

impl LeafHitTestHook for ForegroundLeafHitHook {}
