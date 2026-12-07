//! Post-commit DOM overlay hook ([`DomOverlayLayer`] and [`DomOverlayCommitCtx`]).

#[cfg(target_arch = "wasm32")]
use nativeview_abi::hash::HashMap;
#[cfg(target_arch = "wasm32")]
use nativeview_store::NodeId;
use nativeview_store::{ChangeSet, NodeStore};

/// Borrowed commit context passed to [`DomOverlayLayer::on_commit`].
pub struct DomOverlayCommitCtx<'a> {
    /// Current committed [`NodeStore`].
    pub store: &'a NodeStore,
    /// Change set applied by the current commit.
    pub changes: &'a ChangeSet,
    /// Number of DOM/mirror mutations performed during this commit.
    pub mutation_count: u32,
    /// Commit latency in microseconds.
    pub commit_us: u64,
    /// Live browser mount root element (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    pub mount_root: Option<&'a web_sys::Element>,
    /// Live DOM element map keyed by [`NodeId`] (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    pub live_elements: &'a HashMap<NodeId, web_sys::Element>,
}

/// Optional post-commit DOM overlay hook (e.g. visual layout inspector).
///
/// [`crate::WebBackend`] stores an attached layer inside `Option<Box<OverlaySlot>>` (`8 B`, 1
/// null-check branch when idle).
pub trait DomOverlayLayer {
    /// Called at the end of `WebBackend::commit`. Returns `false` if the layer closed
    /// itself and should be detached by [`crate::WebBackend`].
    fn on_commit(&mut self, ctx: DomOverlayCommitCtx<'_>) -> bool;

    /// Called when `WebBackend::reset` clears the live DOM.
    fn on_reset(&mut self);

    /// Downcast handle for host-side layer control.
    fn as_any(&self) -> &dyn std::any::Any;

    /// Mutable downcast handle for host-side layer control.
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// Thin indirection so `Option<Box<OverlaySlot>>` stays 1 pointer (`8 B`) on [`crate::WebBackend`].
pub(crate) struct OverlaySlot(pub(crate) Box<dyn DomOverlayLayer>);
