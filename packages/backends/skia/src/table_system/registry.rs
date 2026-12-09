//! Slot-indexed [`SkiaTableRegistry`] and [`nativeview_compositor::CompositorPlugins`] impl.

use std::sync::Arc;

use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistry, SlotRegistryIter};
use nativeview_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
use nativeview_store::{NodeId, NodeStore, TableSlot};

#[cfg(test)]
use super::PluginCanvas;
use super::{RemovedNodeLog, SkiaPaintPhase, SkiaTableSystem};

/// Zero-allocation iterator over registered [`SkiaTableSystem`]s in registration (paint) order.
pub type SkiaTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SkiaTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SkiaMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SkiaTableSystem>>;

/// Slot-indexed registry of [`SkiaTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
pub struct SkiaTableRegistry {
    slots: SlotRegistry<Arc<dyn SkiaTableSystem>>,
    may_be_time_varying: u128,
    external_texture: u128,
    paints_directly: u128,
    before_background: u128,
    before_borders: u128,
    invalidates_on_children: u128,
    remove_node: u128,
    suppresses_text: u128,
    edit_handlers: u128,
    external_frames: Arc<ExternalFrameRegistry>,
    wake_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    generation: u64,
    removed: RemovedNodeLog,
}

impl Default for SkiaTableRegistry {
    fn default() -> Self { Self::new() }
}

impl SkiaTableRegistry {
    /// Creates an empty [`SkiaTableRegistry`] with a fresh [`ExternalFrameRegistry`].
    pub fn new() -> Self {
        Self {
            slots: SlotRegistry::new(),
            may_be_time_varying: 0,
            external_texture: 0,
            paints_directly: 0,
            before_background: 0,
            before_borders: 0,
            invalidates_on_children: 0,
            remove_node: 0,
            suppresses_text: 0,
            edit_handlers: 0,
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            wake_sink: None,
            generation: crate::next_plugin_epoch(),
            removed: RemovedNodeLog::new(),
        }
    }

    /// Returns the shared [`ExternalFrameRegistry`] for live camera/video textures.
    #[inline] pub fn external_frames(&self) -> &Arc<ExternalFrameRegistry> { &self.external_frames }
    /// Replaces the shared [`ExternalFrameRegistry`] used by external-texture plugins.
    pub fn set_external_frames(&mut self, registry: Arc<ExternalFrameRegistry>) -> &mut Self { self.external_frames = registry; self }
    /// Registers an [`ExternalFrameSource`] in this registry's [`ExternalFrameRegistry`].
    pub fn register_external_frame_source(&self, source: Arc<dyn ExternalFrameSource>) -> ExternalSourceHandle { self.external_frames.register(source) }

    /// Registers a [`SkiaTableSystem`] plugin for its [`SkiaTableSystem::slot`] and refreshes dispatch bitmasks.
    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        let watched = system.watched_slots();
        let tv = system.may_be_time_varying();
        let ext = system.is_external_texture_system();
        let direct = system.paints_directly();
        let phase = system.paint_phase();
        let bg = phase == SkiaPaintPhase::BeforeBackground;
        let bb = phase == SkiaPaintPhase::BeforeBorders;
        let inv_children = system.invalidates_on_children();
        let handles_remove = system.may_handle_remove_node();
        let supp_text = system.suppresses_text_content();
        let has_edit = system.edit_handler().is_some();
        if let Some(ref sink) = self.wake_sink {
            system.set_wake_sink(Some(Arc::clone(sink)));
        }
        self.slots.register(slot, Arc::new(system), watched);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self.external_texture = (self.external_texture & !bit) | if ext { bit } else { 0 };
        self.paints_directly = (self.paints_directly & !bit) | if direct { bit } else { 0 };
        self.before_background = (self.before_background & !bit) | if bg { bit } else { 0 };
        self.before_borders = (self.before_borders & !bit) | if bb { bit } else { 0 };
        self.invalidates_on_children = (self.invalidates_on_children & !bit) | if inv_children { bit } else { 0 };
        self.remove_node = (self.remove_node & !bit) | if handles_remove { bit } else { 0 };
        self.suppresses_text = (self.suppresses_text & !bit) | if supp_text { bit } else { 0 };
        self.edit_handlers = (self.edit_handlers & !bit) | if has_edit { bit } else { 0 };
        self.generation = crate::next_plugin_epoch();
        self
    }

    /// Returns `true` when no [`SkiaTableSystem`] plugins are registered.
    #[inline] pub fn is_empty(&self) -> bool { self.slots.is_empty() }
    /// Returns the number of registered plugins.
    #[inline] pub fn len(&self) -> usize { self.slots.len() }
    /// Bitmask of all registered table slots.
    #[inline] pub fn registered_mask(&self) -> u128 { self.slots.registered_mask() }
    /// Bitmask of slots whose plugins may be time-varying.
    #[inline] pub fn may_be_time_varying_mask(&self) -> u128 { self.may_be_time_varying }
    /// Bitmask of slots supplying live external textures.
    #[inline] pub fn external_texture_mask(&self) -> u128 { self.external_texture }
    /// Bitmask of slots painting directly onto the live Skia canvas.
    #[inline] pub fn paints_directly_mask(&self) -> u128 { self.paints_directly }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBackground`].
    #[inline] pub fn before_background_mask(&self) -> u128 { self.before_background }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBorders`].
    #[inline] pub fn before_borders_mask(&self) -> u128 { self.before_borders }
    /// Bitmask of slots painting in [`SkiaPaintPhase::Foreground`].
    #[inline] pub fn foreground_mask(&self) -> u128 {
        self.slots.registered_mask() & !(self.before_background | self.before_borders)
    }
    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline] pub fn invalidates_on_children_mask(&self) -> u128 { self.invalidates_on_children }
    /// Bitmask of slots handling per-node removal cleanup.
    #[inline] pub fn remove_node_mask(&self) -> u128 { self.remove_node }
    /// Bitmask of slots suppressing default `TextContent` painting.
    #[inline] pub fn suppresses_text_mask(&self) -> u128 { self.suppresses_text }
    /// Finds the registered plugin owning editable control `node`, if any.
    #[inline]
    pub fn edit_system_for(&self, store: &NodeStore, node: NodeId) -> Option<&Arc<dyn SkiaTableSystem>> {
        let mask = if self.edit_handlers == 0 { 0 } else { store.node_tables(node).raw() & self.edit_handlers };
        if mask == 0 { return None; }
        self.slots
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
            self.slots.for_each_in_mask(self.edit_handlers, |sys| {
                if let Some(h) = sys.edit_handler() { f(h); }
            });
        }
    }
    /// Returns `true` if `f` returns `true` for any registered [`crate::text::edit_host::SkiaEditHandler`].
    #[inline]
    pub fn any_edit_handler(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> bool) -> bool {
        self.edit_handlers != 0 && self.slots.any_in_mask(self.edit_handlers, |sys| sys.edit_handler().is_some_and(&mut f))
    }
    /// Returns the first `Some(R)` produced by `f` across registered [`crate::text::edit_host::SkiaEditHandler`]s.
    #[inline]
    pub fn find_edit_handler<R>(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> Option<R>) -> Option<R> {
        if self.edit_handlers == 0 { return None; }
        let mut out = None;
        self.slots.for_each_in_mask(self.edit_handlers, |sys| {
            if out.is_none() && let Some(h) = sys.edit_handler() { out = f(h); }
        });
        out
    }
    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.slots.watchers_of(slot) }
    /// Registered slots in deterministic registration/paint order.
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { self.slots.order_slots() }
    /// Returns `true` if any registered plugin supplies live external textures.
    #[inline] pub fn has_external_texture_systems(&self) -> bool { self.external_texture != 0 }
    /// Monotonic generation bumped whenever a plugin is registered.
    #[inline] pub fn generation(&self) -> u64 { self.generation }
    /// Looks up the plugin registered for `slot`.
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SkiaTableSystem>> { self.slots.get(slot) }
    /// Iterates over all registered plugins in paint order.
    #[inline] pub fn iter(&self) -> SkiaTableSystemsIter<'_> { self.slots.iter() }
    /// Bitmask of registered plugin slots currently attached to `node`.
    #[inline] pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.slots.active_mask(store, node)
    }

    /// Bitmask of registered plugin slots attached to `node` for `phase`.
    #[inline]
    pub fn active_phase_mask(&self, store: &NodeStore, node: NodeId, phase: SkiaPaintPhase) -> u128 {
        let bits = match phase {
            SkiaPaintPhase::BeforeBackground => self.before_background,
            SkiaPaintPhase::BeforeBorders => self.before_borders,
            SkiaPaintPhase::Foreground => self.foreground_mask(),
        };
        if bits == 0 { 0 } else { store.node_tables(node).raw() & bits }
    }
    /// Returns `true` if `node` carries any registered plugin table.
    #[inline] pub fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_mask(store, node) != 0 }
    /// Returns `true` if `node` carries any foreground plugin table.
    #[inline] pub fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::Foreground) != 0 }
    /// Returns `true` if `node` carries any `BeforeBackground` plugin table.
    #[inline] pub fn has_before_background_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::BeforeBackground) != 0 }
    /// Returns `true` if `node` carries any `BeforeBorders` plugin table.
    #[inline] pub fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::BeforeBorders) != 0 }

    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>)) {
        self.slots.for_each_in_mask(mask, f);
    }

    /// Returns `true` if `f` returns `true` for any plugin in `mask` (0/1-bit fast path).
    #[inline]
    pub fn any_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>) -> bool) -> bool {
        self.slots.any_in_mask(mask, f)
    }

    /// The registered plugins whose table is attached to `node`, in registration (paint) order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> SkiaMaskedSystemsIter<'s> {
        self.slots.iter_masked(self.active_mask(store, node))
    }

    /// Notifies opting-in plugins of `node`'s removal and appends `node` to the removed-node log.
    pub fn remove_node(&mut self, node: NodeId) {
        if self.remove_node != 0 {
            self.slots.for_each_in_mask(self.remove_node, |sys| sys.remove_node(node));
        }
        self.removed.push(node);
    }
    #[inline] pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog { &self.removed }
    /// Resets all registered plugins, edit handlers, and starts a fresh removed-node log.
    pub fn reset(&mut self) {
        for sys in self.slots.iter() {
            sys.reset();
            if let Some(h) = sys.edit_handler() { h.reset_edit_state(); }
        }
        self.removed = RemovedNodeLog::new();
    }
    /// Forwards OS memory pressure `level` to every registered plugin.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in self.slots.iter() { sys.trim_memory(level); }
    }
    /// Invokes [`SkiaTableSystem::begin_frame`] on all direct-painting plugins once per frame.
    #[inline]
    pub fn begin_frame(&self) {
        if self.paints_directly != 0 {
            self.slots.for_each_in_mask(self.paints_directly, |sys| sys.begin_frame());
        }
    }
    /// Notifies all registered plugins that the active Ganesh GPU context was lost.
    pub fn on_gpu_context_lost(&self) {
        for sys in self.slots.iter() { sys.on_gpu_context_lost(); }
    }
    /// Installs or clears the async plugin wake callback on all current and future plugins.
    pub fn set_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.wake_sink = sink.clone();
        for sys in self.slots.iter() { sys.set_wake_sink(sink.clone()); }
    }
    /// Clears coalesced wake flags on all registered plugins.
    pub fn clear_wake_pending(&self) {
        for sys in self.slots.iter() { sys.clear_wake_pending(); }
    }
}

impl nativeview_compositor::CompositorPlugins for SkiaTableRegistry {
    #[inline] fn is_empty(&self) -> bool { SkiaTableRegistry::is_empty(self) }
    #[inline] fn has_slot(&self, slot: TableSlot) -> bool { self.get(slot).is_some() }
    #[inline] fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 { SkiaTableRegistry::active_mask(self, store, node) }
    #[inline] fn before_background_mask(&self) -> u128 { SkiaTableRegistry::before_background_mask(self) }
    #[inline] fn before_borders_mask(&self) -> u128 { SkiaTableRegistry::before_borders_mask(self) }
    #[inline] fn foreground_mask(&self) -> u128 { SkiaTableRegistry::foreground_mask(self) }
    #[inline] fn suppresses_text_mask(&self) -> u128 { SkiaTableRegistry::suppresses_text_mask(self) }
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
