//! Slot-indexed [`SkiaTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::sync::Arc;

use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase, RetainedTableRegistry};
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, TableSet, TableSlot};

#[cfg(test)]
use super::PluginCanvas;
use super::{RemovedNodeLog, SkiaTableSystem};

/// Zero-allocation iterator over registered [`SkiaTableSystem`]s in registration (paint) order.
pub type SkiaTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SkiaTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SkiaMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SkiaTableSystem>>;

impl CompositorTableSystem for dyn SkiaTableSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        SkiaTableSystem::slot(self)
    }
    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        SkiaTableSystem::paint_phase(self)
    }
    #[inline]
    fn watched_slots(&self) -> TableSet {
        SkiaTableSystem::watched_slots(self)
    }
    #[inline]
    fn invalidates_on_children(&self) -> bool {
        SkiaTableSystem::invalidates_on_children(self)
    }
    #[inline]
    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        SkiaTableSystem::prepare_batch(self, store, dirty, detached);
    }
    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        SkiaTableSystem::may_handle_remove_node(self)
    }
    #[inline]
    fn remove_node(&self, node: NodeId) {
        SkiaTableSystem::remove_node(self, node);
    }
    #[inline]
    fn reset(&self) {
        SkiaTableSystem::reset(self);
    }
    #[inline]
    fn suppresses_text_content(&self) -> bool {
        SkiaTableSystem::suppresses_text_content(self)
    }
    #[inline]
    fn edit_handler(&self) -> Option<&dyn nativeview_layout::EditHandler> {
        SkiaTableSystem::edit_handler(self)
    }
}

/// Slot-indexed registry of [`SkiaTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
///
/// Shared slot, phase, watcher and edit-handler queries go through [`Self::retained`]. There is no
/// `Deref`: the shared registry's own `remove_node`, `reset` and `prepare_commit` would skip the
/// removed-node log.
pub struct SkiaTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn SkiaTableSystem>>,
    may_be_time_varying: u128,
    external_texture: u128,
    paints_directly: u128,
    external_frames: Arc<ExternalFrameRegistry>,
    wake_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    removed: RemovedNodeLog,
}

impl Default for SkiaTableRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaTableRegistry {
    /// Creates an empty [`SkiaTableRegistry`] with a fresh [`ExternalFrameRegistry`].
    pub fn new() -> Self {
        Self {
            inner: RetainedTableRegistry::new(),
            may_be_time_varying: 0,
            external_texture: 0,
            paints_directly: 0,
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            wake_sink: None,
            removed: RemovedNodeLog::new(),
        }
    }

    /// The shared registry, for queries.
    #[inline]
    pub fn retained(&self) -> &RetainedTableRegistry<Arc<dyn SkiaTableSystem>> {
        &self.inner
    }

    /// [`RetainedTableRegistry::prepare_commit`], also logging the removed nodes.
    pub(crate) fn prepare_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        plugin_epochs: &mut Vec<u64>,
        plugin_dirty: &mut Vec<NodeId>,
    ) {
        if self.inner.is_empty() {
            return;
        }
        self.inner.prepare_commit(store, changes, plugin_epochs, plugin_dirty, true);
        for &node in &changes.removed {
            self.removed.push(node);
        }
    }

    /// Returns the shared [`ExternalFrameRegistry`] for live camera/video textures.
    #[inline]
    pub fn external_frames(&self) -> &Arc<ExternalFrameRegistry> {
        &self.external_frames
    }
    /// Replaces the shared [`ExternalFrameRegistry`] used by external-texture plugins.
    pub fn set_external_frames(&mut self, registry: Arc<ExternalFrameRegistry>) -> &mut Self {
        self.external_frames = registry;
        self
    }
    /// Registers an [`ExternalFrameSource`] in this registry's [`ExternalFrameRegistry`].
    pub fn register_external_frame_source(
        &self,
        source: Arc<dyn ExternalFrameSource>,
    ) -> ExternalSourceHandle {
        self.external_frames.register(source)
    }

    /// Registers a [`SkiaTableSystem`] plugin for its [`SkiaTableSystem::slot`] and refreshes dispatch bitmasks.
    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        system.register_companions(self);
        let tv = system.may_be_time_varying();
        let ext = system.is_external_texture_system();
        let direct = system.paints_directly();
        if let Some(ref sink) = self.wake_sink {
            system.set_wake_sink(Some(Arc::clone(sink)));
        }
        let sys: Arc<dyn SkiaTableSystem> = Arc::new(system);
        let slot = self.inner.register(sys);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self.external_texture = (self.external_texture & !bit) | if ext { bit } else { 0 };
        self.paints_directly = (self.paints_directly & !bit) | if direct { bit } else { 0 };
        self
    }

    /// Bitmask of slots whose plugins may be time-varying.
    #[inline]
    pub fn may_be_time_varying_mask(&self) -> u128 {
        self.may_be_time_varying
    }
    /// Bitmask of slots supplying live external textures.
    #[inline]
    pub fn external_texture_mask(&self) -> u128 {
        self.external_texture
    }
    /// Bitmask of slots painting directly onto the live Skia canvas.
    #[inline]
    pub fn paints_directly_mask(&self) -> u128 {
        self.paints_directly
    }
    /// Returns `true` if any registered plugin supplies live external textures.
    #[inline]
    pub fn has_external_texture_systems(&self) -> bool {
        self.external_texture != 0
    }

    /// Notifies opting-in plugins of `node`'s removal and appends `node` to the removed-node log.
    pub fn remove_node(&mut self, node: NodeId) {
        self.inner.remove_node(node);
        self.removed.push(node);
    }
    #[inline]
    pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog {
        &self.removed
    }
    /// Resets all registered plugins, edit handlers, and starts a fresh removed-node log.
    pub fn reset(&mut self) {
        self.inner.reset();
        self.removed = RemovedNodeLog::new();
    }
    /// Forwards OS memory pressure `level` to every registered plugin.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in self.inner.iter() {
            sys.trim_memory(level);
        }
    }
    /// Invokes [`SkiaTableSystem::begin_frame`] on all direct-painting plugins once per frame.
    #[inline]
    pub fn begin_frame(&self) {
        if self.paints_directly != 0 {
            self.inner.for_each_in_mask(self.paints_directly, |sys| sys.begin_frame());
        }
    }
    /// Notifies all registered plugins that the active Ganesh GPU context was lost.
    pub fn on_gpu_context_lost(&self) {
        for sys in self.inner.iter() {
            sys.on_gpu_context_lost();
        }
    }
    /// Installs or clears the async plugin wake callback on all current and future plugins.
    pub fn set_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.wake_sink = sink.clone();
        for sys in self.inner.iter() {
            sys.set_wake_sink(sink.clone());
        }
    }
    /// Clears coalesced wake flags on all registered plugins.
    pub fn clear_wake_pending(&self) {
        for sys in self.inner.iter() {
            sys.clear_wake_pending();
        }
    }
}

/// Test plugins: fills `(x, y, w, h)` (node-local logical units) with `color`.
#[cfg(test)]
pub(crate) fn fill_test_rect(
    target: &PluginCanvas<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    color: nativeview_abi::ColorRgba,
) {
    let skia_color = skia_safe::Color::from_argb(color.a, color.r, color.g, color.b);
    let paint = skia_safe::Paint::new(skia_safe::Color4f::from(skia_color), None);
    target.canvas().draw_rect(skia_safe::Rect::from_xywh(x, y, w, h), &paint);
}
