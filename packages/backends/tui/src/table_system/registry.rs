//! Slot-indexed [`TuiTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::sync::Arc;

use nativeview_compositor::{
    CompositorPlugins, PluginPaintPhase, RetainedTableRegistry,
};
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};
use nativeview_layout::EditHandler;
use nativeview_store::{NodeId, NodeStore, TableSlot};

use crate::units::CellRect;

use super::TuiTableSystem;

/// Zero-allocation iterator over registered [`TuiTableSystem`]s in registration (paint) order.
pub type TuiTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn TuiTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type TuiMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn TuiTableSystem>>;

/// Slot-indexed registry of [`TuiTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
pub struct TuiTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn TuiTableSystem>>,
    edit_handlers: u128,
    may_be_time_varying: u128,
}

impl Default for TuiTableRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TuiTableRegistry {
    /// Creates an empty [`TuiTableRegistry`].
    pub fn new() -> Self {
        Self {
            inner: RetainedTableRegistry::new(),
            edit_handlers: 0,
            may_be_time_varying: 0,
        }
    }

    /// Registers a [`TuiTableSystem`] plugin at its [`nativeview_compositor::CompositorTableSystem::slot`].
    pub fn register<S: TuiTableSystem>(&mut self, system: S) -> &mut Self {
        let has_edit = system.edit_handler().is_some();
        let tv = system.may_be_time_varying();
        let sys: Arc<dyn TuiTableSystem> = Arc::new(system);
        let slot = self.inner.register(sys);
        let bit = slot.bit();
        self.edit_handlers = (self.edit_handlers & !bit) | if has_edit { bit } else { 0 };
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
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

    /// Bitmask of slots painting in [`PluginPaintPhase::BeforeBackground`].
    #[inline]
    pub fn before_background_mask(&self) -> u128 {
        self.inner.before_background_mask()
    }

    /// Bitmask of slots painting in [`PluginPaintPhase::BeforeBorders`].
    #[inline]
    pub fn before_borders_mask(&self) -> u128 {
        self.inner.before_borders_mask()
    }

    /// Bitmask of slots painting in [`PluginPaintPhase::Foreground`].
    #[inline]
    pub fn foreground_mask(&self) -> u128 {
        self.inner.foreground_mask()
    }

    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline]
    pub fn invalidates_on_children_mask(&self) -> u128 {
        self.inner.invalidates_on_children_mask()
    }

    /// Bitmask of slots handling per-node removal cleanup.
    #[inline]
    pub fn remove_node_mask(&self) -> u128 {
        self.inner.remove_node_mask()
    }

    /// Bitmask of slots suppressing default `TextContent` painting.
    #[inline]
    pub fn suppresses_text_mask(&self) -> u128 {
        self.inner.suppresses_text_mask()
    }

    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline]
    pub fn watchers_of(&self, slot: TableSlot) -> u128 {
        self.inner.watchers_of(slot)
    }

    /// Registered slots in deterministic registration/paint order.
    #[inline]
    pub fn order_slots(&self) -> &[TableSlot] {
        self.inner.order_slots()
    }

    /// Monotonic generation bumped whenever a plugin is registered.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.inner.generation()
    }

    /// Looks up the plugin registered for `slot`.
    #[inline]
    pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn TuiTableSystem>> {
        self.inner.get(slot)
    }

    /// Iterates over all registered plugins in paint order.
    #[inline]
    pub fn iter(&self) -> TuiTableSystemsIter<'_> {
        self.inner.iter()
    }

    /// Bitmask of registered plugin slots currently attached to `node`.
    #[inline]
    pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.inner.active_mask(store, node)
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

    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn TuiTableSystem>)) {
        self.inner.for_each_in_mask(mask, f);
    }

    /// Iterates over registered plugins attached to `node` in registration (paint) order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> TuiMaskedSystemsIter<'s> {
        self.inner.attached(store, node)
    }

    /// Finds the registered plugin owning editable control `node`, if any.
    #[inline]
    pub fn edit_system_for(
        &self,
        store: &NodeStore,
        node: NodeId,
    ) -> Option<&Arc<dyn TuiTableSystem>> {
        let mask = if self.edit_handlers == 0 {
            0
        } else {
            store.node_tables(node).raw() & self.edit_handlers
        };
        if mask == 0 {
            return None;
        }
        self.inner
            .iter_masked(mask)
            .find(|sys| sys.edit_handler().is_some_and(|h| h.handles_node(store, node)))
    }

    /// Finds the registered [`EditHandler`] owning `node`, if any.
    #[inline]
    pub fn edit_handler_for(&self, store: &NodeStore, node: NodeId) -> Option<&dyn EditHandler> {
        self.edit_system_for(store, node)
            .and_then(|s| s.edit_handler())
    }

    /// Visits every registered [`EditHandler`] in registration order.
    #[inline]
    pub fn for_each_edit_handler(&self, mut f: impl FnMut(&dyn EditHandler)) {
        if self.edit_handlers != 0 {
            self.inner.for_each_in_mask(self.edit_handlers, |sys| {
                if let Some(h) = sys.edit_handler() {
                    f(h);
                }
            });
        }
    }

    /// Returns `true` if `f` returns `true` for any registered [`EditHandler`].
    #[inline]
    pub fn any_edit_handler(&self, mut f: impl FnMut(&dyn EditHandler) -> bool) -> bool {
        self.edit_handlers != 0
            && self
                .inner
                .any_in_mask(self.edit_handlers, |sys| sys.edit_handler().is_some_and(&mut f))
    }

    /// Returns the first `Some(R)` produced by `f` across registered [`EditHandler`]s.
    #[inline]
    pub fn find_edit_handler<R>(
        &self,
        mut f: impl FnMut(&dyn EditHandler) -> Option<R>,
    ) -> Option<R> {
        if self.edit_handlers == 0 {
            return None;
        }
        let mut out = None;
        self.inner.for_each_in_mask(self.edit_handlers, |sys| {
            if out.is_none()
                && let Some(h) = sys.edit_handler()
            {
                out = f(h);
            }
        });
        out
    }

    /// Bitmask of slots whose plugins may vary with wall-clock time.
    #[inline]
    pub fn may_be_time_varying_mask(&self) -> u128 {
        self.may_be_time_varying
    }

    /// Returns `true` when any attached time-varying plugin reports `is_time_varying(store, node)`.
    #[inline]
    pub fn is_node_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        let mask = store.node_tables(node).raw() & self.may_be_time_varying;
        mask != 0 && self.inner.any_in_mask(mask, |sys| sys.is_time_varying(store, node))
    }

    /// Aggregates [`TuiTableSystem::time_varying_state_epoch`] across all `may_be_time_varying`
    /// plugins so [`crate::TuiBackend`] detects external playback/streaming toggles in O(plugins).
    #[inline]
    pub fn time_varying_state_epoch(&self) -> u64 {
        if self.may_be_time_varying == 0 {
            return 0;
        }
        let mut acc = 0u64;
        self.inner.for_each_in_mask(self.may_be_time_varying, |sys| {
            acc = acc.wrapping_add(sys.time_varying_state_epoch());
        });
        acc
    }

    /// Queries attached plugins for a cell-quantized `(norm_x, norm_y)` pointer norm override.
    pub fn cell_pointer_norm(
        &self,
        store: &NodeStore,
        node: NodeId,
        rel_col: i32,
        rel_row: i32,
        bounds: CellRect,
    ) -> Option<(f32, f32)> {
        let mask = self.inner.active_mask(store, node);
        if mask == 0 {
            return None;
        }
        let mut out = None;
        self.inner.for_each_in_mask(mask, |sys| {
            if out.is_none() {
                out = sys.cell_pointer_norm(store, node, rel_col, rel_row, bounds);
            }
        });
        out
    }

    /// Notifies opting-in plugins of `node`'s removal.
    #[inline]
    pub fn remove_node(&self, node: NodeId) {
        self.inner.remove_node(node);
    }

    /// Resets all registered plugins and any exposed edit handlers.
    pub fn reset(&self) {
        for sys in self.inner.iter() {
            sys.reset();
            if let Some(h) = sys.edit_handler() {
                h.reset_edit_state();
            }
        }
    }
}

impl CompositorPlugins for TuiTableRegistry {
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
