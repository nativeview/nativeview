//! Renderer-neutral [`CompositorTableSystem`] contract and slot-indexed
//! [`RetainedTableRegistry`] shared across retained compositor backends (Skia, TUI, and custom
//! renderers).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistry, SlotRegistryIter};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, TableSet, TableSlot};

use crate::hooks::{CompositorPlugins, PluginPaintPhase};

static NEXT_PLUGIN_EPOCH: AtomicU64 = AtomicU64::new(1);

/// Returns a globally unique, strictly non-zero plugin invalidation epoch (`1..`).
#[inline]
pub fn next_plugin_epoch() -> u64 {
    loop {
        let cur = NEXT_PLUGIN_EPOCH.fetch_add(1, Ordering::Relaxed);
        if cur != 0 {
            return cur;
        }
    }
}

/// Bumps the per-node plugin invalidation epoch stored in `plugin_epochs` for `node`, growing
/// the backing dense vector on demand.
#[inline]
pub fn bump_plugin_epoch(plugin_epochs: &mut Vec<u64>, node: NodeId) {
    let idx = node.index();
    if idx >= plugin_epochs.len() {
        plugin_epochs.resize(idx + 1, 0);
    }
    plugin_epochs[idx] = next_plugin_epoch();
}

/// Minimal renderer-neutral supertrait for table-system plugins registered in a
/// [`RetainedTableRegistry`].
///
/// Captures only the compositor and commit-orchestration metadata shared across renderers
/// (`SkiaTableSystem`, `TuiTableSystem`, etc.); renderer-specific paint APIs and GPU state remain
/// in each backend crate.
pub trait CompositorTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Button::slot()`, `Svg::slot()`).
    fn slot(&self) -> TableSlot;

    /// Paint phase within a node's local op sequence where this plugin draws.
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::Foreground
    }

    /// Declarative bitset of other table slots whose changes (including attach/detach) must
    /// invalidate cached output for nodes carrying this plugin's table.
    fn watched_slots(&self) -> TableSet {
        TableSet::EMPTY
    }

    /// Returns `true` when changes to a node's child list (`ChangeSet::children`) must invalidate
    /// cached output for nodes carrying this plugin's table.
    fn invalidates_on_children(&self) -> bool {
        false
    }

    /// Table-major commit preparation hook invoked once per commit when this plugin's table has
    /// dirty or detached owners in `ChangeSet`.
    fn prepare_batch(&self, _store: &NodeStore, _dirty: &[NodeId], _detached: &[NodeId]) {}

    /// Opt-in flag indicating this plugin holds per-node state cleaned up in [`Self::remove_node`].
    ///
    /// Stateless plugins leave the default `false` so bulk unmounts skip them with zero vtable
    /// calls. Systems overriding [`Self::remove_node`] MUST return `true`.
    fn may_handle_remove_node(&self) -> bool {
        false
    }

    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    fn remove_node(&self, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning backend is reset.
    fn reset(&self) {}

    /// When `true`, nodes carrying this plugin's table suppress default `TextContent` painting.
    fn suppresses_text_content(&self) -> bool {
        false
    }

    /// Optional focused-node editing handler exposed by editable-control plugins.
    #[inline]
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        None
    }
}

impl<T: CompositorTableSystem + ?Sized> CompositorTableSystem for Arc<T> {
    #[inline]
    fn slot(&self) -> TableSlot {
        (**self).slot()
    }
    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        (**self).paint_phase()
    }
    #[inline]
    fn watched_slots(&self) -> TableSet {
        (**self).watched_slots()
    }
    #[inline]
    fn invalidates_on_children(&self) -> bool {
        (**self).invalidates_on_children()
    }
    #[inline]
    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        (**self).prepare_batch(store, dirty, detached);
    }
    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        (**self).may_handle_remove_node()
    }
    #[inline]
    fn remove_node(&self, node: NodeId) {
        (**self).remove_node(node);
    }
    #[inline]
    fn reset(&self) {
        (**self).reset();
    }
    #[inline]
    fn suppresses_text_content(&self) -> bool {
        (**self).suppresses_text_content()
    }
    #[inline]
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        (**self).edit_handler()
    }
}

/// Slot-indexed registry of [`CompositorTableSystem`] plugins over [`SlotRegistry`], owning all
/// shared compositor/commit dispatch bitmasks and implementing [`CompositorPlugins`] once.
pub struct RetainedTableRegistry<S> {
    slots: SlotRegistry<S>,
    before_background: u128,
    before_borders: u128,
    invalidates_on_children: u128,
    remove_node: u128,
    suppresses_text: u128,
    edit_handlers: u128,
    generation: u64,
}

impl<S> Default for RetainedTableRegistry<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> RetainedTableRegistry<S> {
    /// Creates an empty [`RetainedTableRegistry`].
    pub fn new() -> Self {
        Self {
            slots: SlotRegistry::new(),
            before_background: 0,
            before_borders: 0,
            invalidates_on_children: 0,
            remove_node: 0,
            suppresses_text: 0,
            edit_handlers: 0,
            generation: next_plugin_epoch(),
        }
    }

    /// Registers `system` at `system.slot()` and refreshes all shared compositor/commit bitmasks.
    pub fn register(&mut self, system: S) -> TableSlot
    where
        S: CompositorTableSystem,
    {
        let slot = system.slot();
        let watched = system.watched_slots();
        let phase = system.paint_phase();
        let bg = phase == PluginPaintPhase::BeforeBackground;
        let bb = phase == PluginPaintPhase::BeforeBorders;
        let inv_children = system.invalidates_on_children();
        let handles_remove = system.may_handle_remove_node();
        let supp_text = system.suppresses_text_content();
        let has_edit = system.edit_handler().is_some();
        self.slots.register(slot, system, watched);
        let bit = slot.bit();
        self.before_background = (self.before_background & !bit) | if bg { bit } else { 0 };
        self.before_borders = (self.before_borders & !bit) | if bb { bit } else { 0 };
        self.invalidates_on_children =
            (self.invalidates_on_children & !bit) | if inv_children { bit } else { 0 };
        self.remove_node = (self.remove_node & !bit) | if handles_remove { bit } else { 0 };
        self.suppresses_text = (self.suppresses_text & !bit) | if supp_text { bit } else { 0 };
        self.edit_handlers = (self.edit_handlers & !bit) | if has_edit { bit } else { 0 };
        self.generation = next_plugin_epoch();
        slot
    }

    /// Returns `true` when no plugins are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Returns the number of registered plugins.
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Bitmask of all registered table slots.
    #[inline]
    pub fn registered_mask(&self) -> u128 {
        self.slots.registered_mask()
    }

    /// Bitmask of slots painting in [`PluginPaintPhase::BeforeBackground`].
    #[inline]
    pub fn before_background_mask(&self) -> u128 {
        self.before_background
    }

    /// Bitmask of slots painting in [`PluginPaintPhase::BeforeBorders`].
    #[inline]
    pub fn before_borders_mask(&self) -> u128 {
        self.before_borders
    }

    /// Bitmask of slots painting in [`PluginPaintPhase::Foreground`].
    #[inline]
    pub fn foreground_mask(&self) -> u128 {
        self.slots.registered_mask() & !(self.before_background | self.before_borders)
    }

    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline]
    pub fn invalidates_on_children_mask(&self) -> u128 {
        self.invalidates_on_children
    }

    /// Bitmask of slots handling per-node removal cleanup.
    #[inline]
    pub fn remove_node_mask(&self) -> u128 {
        self.remove_node
    }

    /// Bitmask of slots suppressing default `TextContent` painting.
    #[inline]
    pub fn suppresses_text_mask(&self) -> u128 {
        self.suppresses_text
    }

    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline]
    pub fn watchers_of(&self, slot: TableSlot) -> u128 {
        self.slots.watchers_of(slot)
    }

    /// Registered slots in deterministic registration/paint order.
    #[inline]
    pub fn order_slots(&self) -> &[TableSlot] {
        self.slots.order_slots()
    }

    /// Monotonic generation bumped whenever a plugin is registered.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Looks up the plugin registered for `slot`.
    #[inline]
    pub fn get(&self, slot: TableSlot) -> Option<&S> {
        self.slots.get(slot)
    }

    /// Iterates over all registered plugins in registration (paint) order.
    #[inline]
    pub fn iter(&self) -> SlotRegistryIter<'_, S> {
        self.slots.iter()
    }

    /// Bitmask of registered plugin slots currently attached to `node`.
    #[inline]
    pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.slots.active_mask(store, node)
    }

    /// Bitmask of registered plugin slots attached to `node` for `phase`.
    #[inline]
    pub fn active_phase_mask(
        &self,
        store: &NodeStore,
        node: NodeId,
        phase: PluginPaintPhase,
    ) -> u128 {
        let bits = match phase {
            PluginPaintPhase::BeforeBackground => self.before_background,
            PluginPaintPhase::BeforeBorders => self.before_borders,
            PluginPaintPhase::Foreground => self.foreground_mask(),
        };
        if bits == 0 {
            0
        } else {
            store.node_tables(node).raw() & bits
        }
    }

    /// Returns `true` if `node` carries any registered plugin table.
    #[inline]
    pub fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.active_mask(store, node) != 0
    }

    /// Returns `true` if `node` carries any foreground plugin table.
    #[inline]
    pub fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.active_phase_mask(store, node, PluginPaintPhase::Foreground) != 0
    }

    /// Returns `true` if `node` carries any `BeforeBackground` plugin table.
    #[inline]
    pub fn has_before_background_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.active_phase_mask(store, node, PluginPaintPhase::BeforeBackground) != 0
    }

    /// Returns `true` if `node` carries any `BeforeBorders` plugin table.
    #[inline]
    pub fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.active_phase_mask(store, node, PluginPaintPhase::BeforeBorders) != 0
    }

    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&S)) {
        self.slots.for_each_in_mask(mask, f);
    }

    /// Returns `true` if `f` returns `true` for any plugin in `mask` (0/1-bit fast path).
    #[inline]
    pub fn any_in_mask(&self, mask: u128, f: impl FnMut(&S) -> bool) -> bool {
        self.slots.any_in_mask(mask, f)
    }

    /// Iterates over plugins matching `mask` in registration (paint) order.
    #[inline]
    pub fn iter_masked(&self, mask: u128) -> MaskedSlotsIter<'_, S> {
        self.slots.iter_masked(mask)
    }

    /// Iterates over registered plugins attached to `node` in registration (paint) order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> MaskedSlotsIter<'s, S> {
        self.slots.iter_masked(self.active_mask(store, node))
    }

    /// Finds the [`EditHandler`] owning `node`, if any.
    #[inline]
    pub fn edit_handler_for(&self, store: &NodeStore, node: NodeId) -> Option<&dyn EditHandler>
    where
        S: CompositorTableSystem,
    {
        if self.edit_handlers == 0 {
            return None;
        }
        self.slots
            .iter_masked(store.node_tables(node).raw() & self.edit_handlers)
            .find_map(|sys| sys.edit_handler().filter(|h| h.handles_node(store, node)))
    }

    /// Visits every registered [`EditHandler`] in registration order.
    #[inline]
    pub fn for_each_edit_handler(&self, mut f: impl FnMut(&dyn EditHandler))
    where
        S: CompositorTableSystem,
    {
        if self.edit_handlers != 0 {
            self.slots.for_each_in_mask(self.edit_handlers, |sys| {
                if let Some(h) = sys.edit_handler() {
                    f(h);
                }
            });
        }
    }

    /// Returns `true` if `f` returns `true` for any registered [`EditHandler`].
    #[inline]
    pub fn any_edit_handler(&self, mut f: impl FnMut(&dyn EditHandler) -> bool) -> bool
    where
        S: CompositorTableSystem,
    {
        self.edit_handlers != 0
            && self
                .slots
                .any_in_mask(self.edit_handlers, |sys| sys.edit_handler().is_some_and(&mut f))
    }

    /// Returns the first `Some(R)` produced by `f` across registered [`EditHandler`]s.
    #[inline]
    pub fn find_edit_handler<R>(
        &self,
        mut f: impl FnMut(&dyn EditHandler) -> Option<R>,
    ) -> Option<R>
    where
        S: CompositorTableSystem,
    {
        self.slots.find_map_in_mask(self.edit_handlers, |sys| f(sys.edit_handler()?))
    }

    /// Dispatches a keyboard press to the [`EditHandler`] owning `node`, returning `(outcome,
    /// visual_changed)` when handled by a registered editable control.
    #[inline]
    pub fn dispatch_edit_key(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        visual_rect: LayoutRect,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> Option<(EditKeyOutcome, bool)>
    where
        S: CompositorTableSystem,
    {
        let h = self.edit_handler_for(ctx.store, node)?;
        let o = h.handle_key(ctx, node, visual_rect, key, clipboard);
        let dirty = matches!(
            o,
            EditKeyOutcome::Consumed { visual_changed: true }
                | EditKeyOutcome::EmitOrFallbackKeydown {
                    visual_changed: true,
                    ..
                }
        );
        Some((o, dirty))
    }

    /// Dispatches a platform IME event to the [`EditHandler`] owning `node`.
    #[inline]
    pub fn dispatch_edit_ime(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome
    where
        S: CompositorTableSystem,
    {
        let Some(h) = self.edit_handler_for(ctx.store, node) else {
            return EditOutcome::default();
        };
        h.handle_ime(ctx, node, event)
    }

    /// Dispatches an accessibility edit operation to the [`EditHandler`] owning `node`.
    #[inline]
    pub fn dispatch_a11y_edit(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        op: A11yEditOp<'_>,
    ) -> Option<EditOutcome>
    where
        S: CompositorTableSystem,
    {
        self.edit_handler_for(ctx.store, node)?
            .handle_a11y_edit(ctx, node, op)
    }

    /// Returns `true` when the [`EditHandler`] owning `node` requests blurring after submit.
    #[inline]
    pub fn should_blur_after_submit(&self, store: &NodeStore, node: NodeId) -> bool
    where
        S: CompositorTableSystem,
    {
        self.edit_handler_for(store, node)
            .is_some_and(|h| h.should_blur_after_submit(store, node))
    }

    /// Synchronizes plugin commit hooks (`remove_node`, `prepare_batch`, watcher invalidation,
    /// resource-change invalidation, and `invalidates_on_children`), bumping per-node plugin
    /// epochs and appending invalidated nodes into `plugin_dirty`.
    ///
    /// When `include_lifecycle_nodes` is `true`, `changes.created` and `changes.removed` also bump
    /// plugin epochs and enter `plugin_dirty`.
    pub fn prepare_commit(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        plugin_epochs: &mut Vec<u64>,
        plugin_dirty: &mut Vec<NodeId>,
        include_lifecycle_nodes: bool,
    ) where
        S: CompositorTableSystem,
    {
        if self.is_empty() {
            return;
        }
        if include_lifecycle_nodes {
            for &id in changes.created.iter().chain(changes.removed.iter()) {
                bump_plugin_epoch(plugin_epochs, id);
                plugin_dirty.push(id);
            }
        }
        for &id in &changes.removed {
            self.remove_node(id);
        }
        for tc in changes.tables() {
            let slot = tc.slot;
            if let Some(sys) = self.get(slot) {
                sys.prepare_batch(store, &tc.nodes, &tc.detached);
                for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                    bump_plugin_epoch(plugin_epochs, id);
                    plugin_dirty.push(id);
                }
                if (self.remove_node & slot.bit()) != 0 {
                    for &id in &tc.detached {
                        sys.remove_node(id);
                    }
                }
            }
            let watchers = self.watchers_of(slot);
            if watchers != 0 {
                for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                    if store.is_live(id) && (store.node_tables(id).raw() & watchers) != 0 {
                        bump_plugin_epoch(plugin_epochs, id);
                        plugin_dirty.push(id);
                    }
                }
            }
        }
        let res_start = plugin_dirty.len();
        store.for_each_slot_owner_referencing_changed_resources(
            self.order_slots(),
            changes,
            |_, owner| plugin_dirty.push(owner),
        );
        for &owner in &plugin_dirty[res_start..] {
            bump_plugin_epoch(plugin_epochs, owner);
        }
        if self.invalidates_on_children != 0 && !changes.children.is_empty() {
            for &id in &changes.children {
                if store.is_live(id)
                    && (store.node_tables(id).raw() & self.invalidates_on_children) != 0
                {
                    bump_plugin_epoch(plugin_epochs, id);
                    plugin_dirty.push(id);
                }
            }
        }
    }

    /// Notifies opting-in plugins of `node`'s removal.
    #[inline]
    pub fn remove_node(&self, node: NodeId)
    where
        S: CompositorTableSystem,
    {
        if self.remove_node != 0 {
            self.slots
                .for_each_in_mask(self.remove_node, |sys| sys.remove_node(node));
        }
    }

    /// Resets all registered plugins and any exposed [`EditHandler`]s.
    #[inline]
    pub fn reset(&self)
    where
        S: CompositorTableSystem,
    {
        for sys in self.slots.iter() {
            sys.reset();
            if let Some(h) = sys.edit_handler() {
                h.reset_edit_state();
            }
        }
    }
}

impl<S> CompositorPlugins for RetainedTableRegistry<S> {
    #[inline]
    fn is_empty(&self) -> bool {
        RetainedTableRegistry::is_empty(self)
    }

    #[inline]
    fn has_slot(&self, slot: TableSlot) -> bool {
        self.get(slot).is_some()
    }

    #[inline]
    fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        RetainedTableRegistry::active_mask(self, store, node)
    }

    #[inline]
    fn before_background_mask(&self) -> u128 {
        RetainedTableRegistry::before_background_mask(self)
    }

    #[inline]
    fn before_borders_mask(&self) -> u128 {
        RetainedTableRegistry::before_borders_mask(self)
    }

    #[inline]
    fn foreground_mask(&self) -> u128 {
        RetainedTableRegistry::foreground_mask(self)
    }

    #[inline]
    fn suppresses_text_mask(&self) -> u128 {
        RetainedTableRegistry::suppresses_text_mask(self)
    }
}
