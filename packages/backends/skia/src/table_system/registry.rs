//! Slot-indexed [`SkiaTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, NvParamOverride, SurfaceId};
use nativeview_compositor::RetainedTableRegistry;
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_engine::{finalize_param_overrides_vec, param_overrides_slice_of};
use nativeview_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

#[cfg(test)]
use super::PluginCanvas;
use super::{RemovedNodeLog, SkiaTableSystem};

/// Zero-allocation iterator over registered [`SkiaTableSystem`]s in registration (paint) order.
pub type SkiaTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SkiaTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SkiaMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SkiaTableSystem>>;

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
    emits_events: u128,
    external_frames: Arc<ExternalFrameRegistry>,
    wake_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    reduced_motion: bool,
    removed: RemovedNodeLog,
    param_overrides: Vec<NvParamOverride>,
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
            emits_events: 0,
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            wake_sink: None,
            reduced_motion: false,
            removed: RemovedNodeLog::new(),
            param_overrides: Vec::new(),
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

    /// Registers a [`SkiaTableSystem`] plugin for its [`nativeview_compositor::CompositorTableSystem::slot`] and refreshes dispatch bitmasks.
    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        system.register_companions(self);
        system.set_reduce_animations(self.reduced_motion);
        let tv = system.may_be_time_varying();
        let ext = system.is_external_texture_system();
        let direct = system.paints_directly();
        let events = system.emits_events();
        if let Some(ref sink) = self.wake_sink {
            system.set_wake_sink(Some(Arc::clone(sink)));
        }
        let sys: Arc<dyn SkiaTableSystem> = Arc::new(system);
        let slot = self.inner.register(sys);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self.external_texture = (self.external_texture & !bit) | if ext { bit } else { 0 };
        self.paints_directly = (self.paints_directly & !bit) | if direct { bit } else { 0 };
        self.emits_events = (self.emits_events & !bit) | if events { bit } else { 0 };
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
        self.param_overrides.clear();
    }

    /// Mutable access to the reusable sorted [`NvParamOverride`] slab for this frame.
    #[inline]
    pub fn param_overrides_mut(&mut self) -> &mut Vec<NvParamOverride> {
        &mut self.param_overrides
    }

    /// Finalizes (sanitizes, sorts, and deduplicates) the stored [`NvParamOverride`] slab in place.
    #[inline]
    pub fn finalize_param_overrides(&mut self) {
        finalize_param_overrides_vec(&mut self.param_overrides);
    }

    /// O(log N) lookup returning active [`NvParamOverride`] records targeting `node`.
    #[inline]
    pub fn param_overrides_of(&self, node: NodeId) -> &[NvParamOverride] {
        param_overrides_slice_of(&self.param_overrides, node)
    }

    /// Returns `true` when no parameter overrides are currently stored.
    #[inline]
    pub fn param_overrides_is_empty(&self) -> bool {
        self.param_overrides.is_empty()
    }
    pub(crate) fn set_reduce_animations(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            for system in self.inner.iter() {
                system.set_reduce_animations(reduced);
            }
        }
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

    /// Drains pending plugin events (e.g. image decode failures) from opting-in plugins into `out`.
    #[inline]
    pub fn drain_events(&self, surface: SurfaceId, out: &mut EventBatchBuf) {
        if self.emits_events != 0 {
            self.inner
                .for_each_in_mask(self.emits_events, |sys| sys.drain_events(surface, out));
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
