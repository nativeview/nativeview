//! Slot-indexed [`SvgTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::sync::Arc;

use nativeview_compositor::{CompositorPlugins, PluginPaintPhase, RetainedTableRegistry};
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_store::{NodeId, NodeStore, TableSlot};

use super::SvgTableSystem;

/// Zero-allocation iterator over registered [`SvgTableSystem`]s in registration (paint) order.
pub type SvgTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SvgTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SvgMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SvgTableSystem>>;

/// Slot-indexed registry of [`SvgTableSystem`] plugins.
pub struct SvgTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn SvgTableSystem>>,
}

impl Default for SvgTableRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SvgTableRegistry {
    /// Creates an empty [`SvgTableRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: RetainedTableRegistry::new(),
        }
    }

    /// Registers an [`SvgTableSystem`] plugin at its [`nativeview_compositor::CompositorTableSystem::slot`].
    pub fn register<S: SvgTableSystem>(&mut self, system: S) -> &mut Self {
        let sys: Arc<dyn SvgTableSystem> = Arc::new(system);
        self.inner.register(sys);
        self
    }

    /// Returns `true` when no plugins are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Returns the number of registered plugins.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Bitmask of all registered table slots.
    #[inline]
    pub fn registered_mask(&self) -> u128 {
        self.inner.registered_mask()
    }

    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline]
    pub fn invalidates_on_children_mask(&self) -> u128 {
        self.inner.invalidates_on_children_mask()
    }

    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline]
    pub fn watchers_of(&self, slot: TableSlot) -> u128 {
        self.inner.watchers_of(slot)
    }

    /// Looks up the plugin registered for `slot`.
    #[inline]
    pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SvgTableSystem>> {
        self.inner.get(slot)
    }

    /// Iterates over all registered plugins in paint order.
    #[inline]
    pub fn iter(&self) -> SvgTableSystemsIter<'_> {
        self.inner.iter()
    }

    /// Bitmask of registered plugin slots attached to `node` for `phase`.
    #[inline]
    pub fn active_phase_mask(
        &self,
        store: &NodeStore,
        node: NodeId,
        phase: PluginPaintPhase,
    ) -> u128 {
        self.inner.active_phase_mask(store, node, phase)
    }

    /// Invokes `f` for each plugin in `mask` in registration order.
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SvgTableSystem>)) {
        self.inner.for_each_in_mask(mask, f);
    }

    /// Iterates over registered plugins attached to `node` in registration order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> SvgMaskedSystemsIter<'s> {
        self.inner.attached(store, node)
    }

    /// Notifies opting-in plugins of `node`'s removal.
    #[inline]
    pub fn remove_node(&self, node: NodeId) {
        self.inner.remove_node(node);
    }

    /// Resets all registered plugins.
    #[inline]
    pub fn reset(&self) {
        self.inner.reset();
    }
}

impl CompositorPlugins for SvgTableRegistry {
    #[inline]
    fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    #[inline]
    fn has_slot(&self, slot: TableSlot) -> bool {
        self.inner.has_slot(slot)
    }

    #[inline]
    fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.inner.active_mask(store, node)
    }

    #[inline]
    fn before_background_mask(&self) -> u128 {
        self.inner.before_background_mask()
    }

    #[inline]
    fn before_borders_mask(&self) -> u128 {
        self.inner.before_borders_mask()
    }

    #[inline]
    fn foreground_mask(&self) -> u128 {
        self.inner.foreground_mask()
    }

    #[inline]
    fn suppresses_text_mask(&self) -> u128 {
        self.inner.suppresses_text_mask()
    }
}
