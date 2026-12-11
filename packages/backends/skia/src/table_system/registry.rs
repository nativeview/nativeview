//! Slot-indexed [`SkiaTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::sync::Arc;

use nativeview_compositor::{
    CompositorPlugins, CompositorTableSystem, PluginPaintPhase, RetainedTableRegistry,
};
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
use nativeview_store::{NodeId, NodeStore, TableSet, TableSlot};

#[cfg(test)]
use super::PluginCanvas;
use super::{RemovedNodeLog, SkiaPaintPhase, SkiaTableSystem};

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
}

/// Slot-indexed registry of [`SkiaTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
pub struct SkiaTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn SkiaTableSystem>>,
    may_be_time_varying: u128,
    external_texture: u128,
    paints_directly: u128,
    edit_handlers: u128,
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
            edit_handlers: 0,
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            wake_sink: None,
            removed: RemovedNodeLog::new(),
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
        let tv = system.may_be_time_varying();
        let ext = system.is_external_texture_system();
        let direct = system.paints_directly();
        let has_edit = system.edit_handler().is_some();
        if let Some(ref sink) = self.wake_sink {
            system.set_wake_sink(Some(Arc::clone(sink)));
        }
        let sys: Arc<dyn SkiaTableSystem> = Arc::new(system);
        let slot = self.inner.register(sys);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self.external_texture = (self.external_texture & !bit) | if ext { bit } else { 0 };
        self.paints_directly = (self.paints_directly & !bit) | if direct { bit } else { 0 };
        self.edit_handlers = (self.edit_handlers & !bit) | if has_edit { bit } else { 0 };
        self
    }

    /// Returns `true` when no [`SkiaTableSystem`] plugins are registered.
    #[inline] pub fn is_empty(&self) -> bool { self.inner.is_empty() }
    /// Returns the number of registered plugins.
    #[inline] pub fn len(&self) -> usize { self.inner.len() }
    /// Bitmask of all registered table slots.
    #[inline] pub fn registered_mask(&self) -> u128 { self.inner.registered_mask() }
    /// Bitmask of slots whose plugins may be time-varying.
    #[inline] pub fn may_be_time_varying_mask(&self) -> u128 { self.may_be_time_varying }
    /// Bitmask of slots supplying live external textures.
    #[inline] pub fn external_texture_mask(&self) -> u128 { self.external_texture }
    /// Bitmask of slots painting directly onto the live Skia canvas.
    #[inline] pub fn paints_directly_mask(&self) -> u128 { self.paints_directly }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBackground`].
    #[inline] pub fn before_background_mask(&self) -> u128 { self.inner.before_background_mask() }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBorders`].
    #[inline] pub fn before_borders_mask(&self) -> u128 { self.inner.before_borders_mask() }
    /// Bitmask of slots painting in [`SkiaPaintPhase::Foreground`].
    #[inline] pub fn foreground_mask(&self) -> u128 { self.inner.foreground_mask() }
    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline] pub fn invalidates_on_children_mask(&self) -> u128 { self.inner.invalidates_on_children_mask() }
    /// Bitmask of slots handling per-node removal cleanup.
    #[inline] pub fn remove_node_mask(&self) -> u128 { self.inner.remove_node_mask() }
    /// Bitmask of slots suppressing default `TextContent` painting.
    #[inline] pub fn suppresses_text_mask(&self) -> u128 { self.inner.suppresses_text_mask() }

    /// Finds the registered plugin owning editable control `node`, if any.
    #[inline]
    pub fn edit_system_for(&self, store: &NodeStore, node: NodeId) -> Option<&Arc<dyn SkiaTableSystem>> {
        let mask = if self.edit_handlers == 0 { 0 } else { store.node_tables(node).raw() & self.edit_handlers };
        if mask == 0 { return None; }
        self.inner
            .iter_masked(mask)
            .find(|sys| sys.edit_handler().is_some_and(|h| h.handles_node(store, node)))
    }
    /// Finds the [`crate::text::edit_host::SkiaEditHandler`] owning `node`, if any.
    #[inline]
    pub fn edit_handler_for(&self, store: &NodeStore, node: NodeId) -> Option<&dyn crate::text::edit_host::SkiaEditHandler> {
        self.edit_system_for(store, node).and_then(|s| s.edit_handler())
    }
    /// Visits every registered [`crate::text::edit_host::SkiaEditHandler`] in registration order.
    #[inline]
    pub fn for_each_edit_handler(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler)) {
        if self.edit_handlers != 0 {
            self.inner.for_each_in_mask(self.edit_handlers, |sys| {
                if let Some(h) = sys.edit_handler() { f(h); }
            });
        }
    }
    /// Returns `true` if `f` returns `true` for any registered [`crate::text::edit_host::SkiaEditHandler`].
    #[inline]
    pub fn any_edit_handler(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> bool) -> bool {
        self.edit_handlers != 0 && self.inner.any_in_mask(self.edit_handlers, |sys| sys.edit_handler().is_some_and(&mut f))
    }
    /// Returns the first `Some(R)` produced by `f` across registered [`crate::text::edit_host::SkiaEditHandler`]s.
    #[inline]
    pub fn find_edit_handler<R>(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> Option<R>) -> Option<R> {
        if self.edit_handlers == 0 { return None; }
        let mut out = None;
        self.inner.for_each_in_mask(self.edit_handlers, |sys| {
            if out.is_none() && let Some(h) = sys.edit_handler() { out = f(h); }
        });
        out
    }

    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.inner.watchers_of(slot) }
    /// Registered slots in deterministic registration/paint order.
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { self.inner.order_slots() }
    /// Returns `true` if any registered plugin supplies live external textures.
    #[inline] pub fn has_external_texture_systems(&self) -> bool { self.external_texture != 0 }
    /// Monotonic generation bumped whenever a plugin is registered.
    #[inline] pub fn generation(&self) -> u64 { self.inner.generation() }
    /// Looks up the plugin registered for `slot`.
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SkiaTableSystem>> { self.inner.get(slot) }
    /// Iterates over all registered plugins in paint order.
    #[inline] pub fn iter(&self) -> SkiaTableSystemsIter<'_> { self.inner.iter() }
    /// Bitmask of registered plugin slots currently attached to `node`.
    #[inline] pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 { self.inner.active_mask(store, node) }
    /// Bitmask of registered plugin slots attached to `node` for `phase`.
    #[inline]
    pub fn active_phase_mask(&self, store: &NodeStore, node: NodeId, phase: SkiaPaintPhase) -> u128 {
        self.inner.active_phase_mask(store, node, phase)
    }
    /// Returns `true` if `node` carries any registered plugin table.
    #[inline] pub fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool { self.inner.has_any_on(store, node) }
    /// Returns `true` if `node` carries any foreground plugin table.
    #[inline] pub fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool { self.inner.has_foreground_on(store, node) }
    /// Returns `true` if `node` carries any `BeforeBackground` plugin table.
    #[inline] pub fn has_before_background_on(&self, store: &NodeStore, node: NodeId) -> bool { self.inner.has_before_background_on(store, node) }
    /// Returns `true` if `node` carries any `BeforeBorders` plugin table.
    #[inline] pub fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool { self.inner.has_before_borders_on(store, node) }
    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline] pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>)) { self.inner.for_each_in_mask(mask, f); }
    /// Returns `true` if `f` returns `true` for any plugin in `mask` (0/1-bit fast path).
    #[inline] pub fn any_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>) -> bool) -> bool { self.inner.any_in_mask(mask, f) }
    /// The registered plugins whose table is attached to `node`, in registration (paint) order.
    #[inline] pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> SkiaMaskedSystemsIter<'s> { self.inner.attached(store, node) }

    /// Notifies opting-in plugins of `node`'s removal and appends `node` to the removed-node log.
    pub fn remove_node(&mut self, node: NodeId) {
        self.inner.remove_node(node);
        self.removed.push(node);
    }
    #[inline] pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog { &self.removed }
    /// Resets all registered plugins, edit handlers, and starts a fresh removed-node log.
    pub fn reset(&mut self) {
        for sys in self.inner.iter() {
            sys.reset();
            if let Some(h) = sys.edit_handler() { h.reset_edit_state(); }
        }
        self.removed = RemovedNodeLog::new();
    }
    /// Forwards OS memory pressure `level` to every registered plugin.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in self.inner.iter() { sys.trim_memory(level); }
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
        for sys in self.inner.iter() { sys.on_gpu_context_lost(); }
    }
    /// Installs or clears the async plugin wake callback on all current and future plugins.
    pub fn set_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.wake_sink = sink.clone();
        for sys in self.inner.iter() { sys.set_wake_sink(sink.clone()); }
    }
    /// Clears coalesced wake flags on all registered plugins.
    pub fn clear_wake_pending(&self) {
        for sys in self.inner.iter() { sys.clear_wake_pending(); }
    }
}

impl CompositorPlugins for SkiaTableRegistry {
    #[inline] fn is_empty(&self) -> bool { self.inner.is_empty() }
    #[inline] fn has_slot(&self, slot: TableSlot) -> bool { self.inner.has_slot(slot) }
    #[inline] fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 { self.inner.active_mask(store, node) }
    #[inline] fn before_background_mask(&self) -> u128 { self.inner.before_background_mask() }
    #[inline] fn before_borders_mask(&self) -> u128 { self.inner.before_borders_mask() }
    #[inline] fn foreground_mask(&self) -> u128 { self.inner.foreground_mask() }
    #[inline] fn suppresses_text_mask(&self) -> u128 { self.inner.suppresses_text_mask() }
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
