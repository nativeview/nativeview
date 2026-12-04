//! Generic intrinsic leaf-measurement extension point ([`LeafMeasureHook`]) for capability tables
//! (e.g. `TextInput`, `Image`, `Toggle`, `Gauge`, `Video`, `WebView`, `Camera`).
//!
//! Hooks are stored in a [`SlotRegistry`](nve_engine::ext::slot_registry::SlotRegistry) on the
//! layout engine: an empty registry is 32 B inline and exits in 1 branch with zero heap
//! allocations, while populated registries dispatch in O(1) via the node's `TableSet` bitmask.

use nve_store::{NodeId, NodeStore};

pub use taffy::geometry::Size;
pub use taffy::style::AvailableSpace;

/// Intrinsic content-box measurement hook registered per [`nve_store::TableSlot`] on
/// [`crate::StoreLayoutEngine::register_measure_hook`].
///
/// Returning `Some(size)` supplies the leaf's content-box dimensions in logical points (non-finite
/// or negative components clamp to `0.0`); returning `None` falls through to the next matching
/// hook or default `aspect-ratio` / `Size::ZERO` sizing.
pub trait LeafMeasureHook: Send + Sync {
    /// Measures a leaf node's intrinsic content size `(width, height)` in logical points.
    fn measure(
        &self,
        store: &NodeStore,
        node: NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Option<Size<f32>>;
}
