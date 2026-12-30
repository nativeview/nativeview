//! Skia adapter for `nativeview-context-menu` (`SkiaTableSystem`).
//!
//! Renders an interactive popup menu surface via Skia when a [`ContextMenu`] node is active,
//! supporting rounded chrome, tri-state checkmarks, destructive red items, nested submenus,
//! inline sections, separator lines, live deferred item updates, pointer hit-testing, and
//! keyboard navigation. Defers cleanly (`return false`) when closed so host node content and
//! children render untouched.

#![warn(missing_docs)]

pub mod cascade;
mod hit_cache;
mod layout;
mod placement;
mod overlay;
mod paint_panel;
pub mod state;
mod sync;

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, InteractionEvent, ScrubTarget, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, SkiaBackend, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_context_menu::{ContextMenu, ContextMenuEventBufExt, MenuPopup};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Interaction, is_open_overlay};

pub use cascade::CascadePanel;
pub use overlay::ContextMenuPaintLayer;
pub use state::{
    ContextMenuHit, ContextMenuPopupState, PlacedAccessory, PlacedChildHit, PlacedPreview,
    SkiaMenuRow,
};

use hit_cache::AccessoryLiveHitCache;
use state::PopupSyncOutcome;

#[derive(Debug, Default)]
struct ActiveState {
    popup: Option<ContextMenuPopupState>,
    pending_close: Option<NodeId>,
    visual_dirty: bool,
    layout_gen: u64,
    highlight_gen: u64,
    hit_cache: AccessoryLiveHitCache,
}

/// [`SkiaTableSystem`] plugin managing and painting interactive [`ContextMenu`] popups on Skia.
#[derive(Debug, Default, Clone)]
pub struct ContextMenuSkiaSystem {
    state: Arc<Mutex<ActiveState>>,
}

impl ContextMenuSkiaSystem {
    /// Creates a new [`ContextMenuSkiaSystem`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the context menu attached to `node` at `(x, y)` clamped inside `(view_w, view_h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &self,
        store: &NodeStore,
        node: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.show(ContextMenuPopupState::open(store, node, x, y, view_w, view_h, surface, timestamp, events))
    }

    fn show(&self, popup: Option<ContextMenuPopupState>) -> bool {
        let Some(popup) = popup else { return false };
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.popup = Some(popup);
        guard.pending_close = None;
        guard.visual_dirty = true;
        guard.layout_gen = guard.layout_gen.wrapping_add(1);
        guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
        guard.hit_cache.clear();
        true
    }

    fn find_menu_ancestor(store: &NodeStore, target: NodeId) -> Option<NodeId> {
        let mut cur = target;
        let mut found = None;
        for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
            if !store.is_live(cur) {
                return None;
            }
            if store.try_row::<Interaction>(cur).is_some_and(|i| i.disabled()) {
                return None;
            }
            if found.is_none() {
                if store.try_row::<ContextMenu>(cur).is_some() {
                    found = Some(cur);
                } else if is_open_overlay(store, cur)
                    || store.try_row::<Interaction>(cur).is_some_and(|i| i.listeners().contains(InteractionEvent::ContextMenu))
                {
                    // A menu on the layer itself qualifies. Above it only disabled
                    // ancestors matter, and only if a trigger was already found.
                    return None;
                }
            }
            let Some(parent) = store.parent(cur) else {
                break;
            };
            if parent == cur {
                break;
            }
            cur = parent;
        }
        found
    }

    /// Opens the nearest `nv.context_menu` at `(x, y)`, searching from `target` through the
    /// innermost open overlay root. Stops and returns `false` if a closer ancestor listens to
    /// `InteractionEvent::ContextMenu` without a `ContextMenu` row (preserving Custom mode).
    /// `touch`: a finger asked for the menu.
    #[allow(clippy::too_many_arguments)]
    pub fn open_for_ancestor(
        &self,
        store: &NodeStore,
        target: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
        touch: bool,
    ) -> bool {
        let Some(node) = Self::find_menu_ancestor(store, target) else {
            return false;
        };
        let popup = ContextMenuPopupState::open(store, node, x, y, view_w, view_h, surface, timestamp, events)
            .map(|popup| if touch { popup.for_touch(store) } else { popup });
        self.show(popup)
    }

    /// Like [`Self::open_for_ancestor`], using the live `backend`'s layout, scale factor,
    /// `MediaEnv`, `TextMeasurer`, `LeafMeasureHook`s, and trigger bounds so placement and
    /// top-layer paint share one authoritative subtree pass.
    #[allow(clippy::too_many_arguments)]
    pub fn open_for_ancestor_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        target: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
        touch: bool,
    ) -> bool {
        let Some(node) = Self::find_menu_ancestor(store, target) else {
            return false;
        };
        self.show(ContextMenuPopupState::open_in_backend(
            backend, store, node, x, y, view_w, view_h, surface, timestamp, events, touch,
        ))
    }

    /// Dismisses any open popup, pushing `WillClose` and `DidClose` into `events` when supplied.
    pub fn dismiss(
        &self,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: Option<&mut EventBatchBuf>,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_close = None;
        let Some(popup) = guard.popup.take() else {
            return false;
        };
        guard.visual_dirty = true;
        guard.layout_gen = guard.layout_gen.wrapping_add(1);
        guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
        if let Some(ev) = events {
            ev.push_context_menu_will_close(surface, popup.node(), timestamp);
            ev.push_context_menu_did_close(surface, popup.node(), timestamp);
        }
        true
    }

    /// Borrows the active popup and its `(layout_gen, highlight_gen)` without cloning.
    #[inline]
    pub(crate) fn with_active_popup_gens<R>(
        &self,
        f: impl FnOnce(Option<&ContextMenuPopupState>, u64, u64) -> R,
    ) -> R {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(guard.popup.as_ref(), guard.layout_gen, guard.highlight_gen)
    }

    /// Updates whether the configured preview is currently visible for hit-testing (0 allocs).
    #[inline]
    pub(crate) fn set_preview_visible(&self, visible: bool) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(popup) = guard.popup.as_mut() {
            popup.set_preview_visible(visible);
        }
    }

    /// Re-measures and re-places panel labels, preview, trigger rect, and accessories against live
    /// `backend` + `store` when font/media/scale/frame-hook epochs change without a store commit.
    pub(crate) fn refresh_layout_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
    ) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(popup) = guard.popup.as_mut() {
            popup.refresh_layout_in_backend(backend, store);
            guard.visual_dirty = true;
            guard.layout_gen = guard.layout_gen.wrapping_add(1);
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            guard.hit_cache.clear();
        }
    }

    pub(crate) fn refresh_extras_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
    ) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(popup) = guard.popup.as_mut()
            && popup.refresh_extras_in_backend(backend, store)
        {
            guard.visual_dirty = true;
            guard.layout_gen = guard.layout_gen.wrapping_add(1);
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            guard.hit_cache.clear();
        }
    }

    /// Returns `true` when a context menu popup is currently open.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .popup
            .is_some()
    }

    /// Clones a snapshot of the currently open popup state, if any.
    #[inline]
    pub fn active_popup(&self) -> Option<ContextMenuPopupState> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .popup
            .clone()
    }

    /// Hit-tests `(x, y)` against the active popup overlay stack (cascade, menu, interactive
    /// accessories, and preview).
    #[inline]
    pub fn hit_test_stack(&self, x: f32, y: f32) -> Option<ContextMenuHit> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .popup
            .as_ref()
            .and_then(|popup| popup.hit_test_stack(x, y))
    }

    /// What releasing a held pointer at `(x, y)` would activate in the open popup
    /// ([`ContextMenuPopupState::scrub_target`]).
    pub fn scrub_target(&self, x: f32, y: f32) -> Option<ScrubTarget> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.popup.as_ref()?.scrub_target(x, y)
    }

    /// Live backend-aware variant of [`Self::scrub_target`] using the engine's transform-,
    /// rounded-clip-, `clip-path`-, and `HookOverrides`-aware subtree walker against a retained
    /// scratch cache (zero steady-state allocations on unchanged accessories).
    pub fn scrub_target_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<ScrubTarget> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let layout_gen = guard.layout_gen;
        let ActiveState { popup, hit_cache, .. } = &mut *guard;
        let popup = popup.as_ref()?;
        hit_cache.sync_for_popup(popup, layout_gen, backend, store);
        popup.scrub_target_cached(backend, store, hit_cache, x, y)
    }

    /// Routes pointer hover to the active popup.
    pub fn handle_pointer_move(&self, x: f32, y: f32) -> bool {
        self.handle_pointer_move_at(x, y, 0)
    }

    fn mutate_popup_hover(&self, f: impl FnOnce(&mut ContextMenuPopupState) -> bool) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cas_before = guard.popup.as_ref().and_then(|p| p.cascade.as_ref().map(|c| c.submenu_id));
        let changed = guard.popup.as_mut().is_some_and(f);
        if changed {
            let cas_after = guard.popup.as_ref().and_then(|p| p.cascade.as_ref().map(|c| c.submenu_id));
            guard.visual_dirty = true;
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            if cas_before != cas_after {
                guard.layout_gen = guard.layout_gen.wrapping_add(1);
            }
        }
        changed
    }

    fn dispatch_popup_action(&self, f: impl FnOnce(&mut ContextMenuPopupState) -> bool) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(popup) = guard.popup.as_mut() else {
            return false;
        };
        if !f(popup) {
            guard.popup = None;
            guard.pending_close = None;
        }
        guard.visual_dirty = true;
        guard.layout_gen = guard.layout_gen.wrapping_add(1);
        guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
        true
    }

    fn sync_popup_from_store(
        &self,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
        sync_fn: impl FnOnce(&mut ContextMenuPopupState, SurfaceId, TimestampUs, &mut EventBatchBuf) -> PopupSyncOutcome,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut visual_changed = std::mem::take(&mut guard.visual_dirty);
        if let Some(closed_node) = guard.pending_close.take() {
            events.push_context_menu_will_close(surface, closed_node, timestamp);
            events.push_context_menu_did_close(surface, closed_node, timestamp);
            visual_changed = true;
        }
        if let Some(popup) = guard.popup.as_mut() {
            match sync_fn(popup, surface, timestamp, events) {
                PopupSyncOutcome::Closed => {
                    guard.popup = None;
                    guard.layout_gen = guard.layout_gen.wrapping_add(1);
                    guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
                    guard.hit_cache.clear();
                    visual_changed = true;
                }
                PopupSyncOutcome::Changed => {
                    guard.layout_gen = guard.layout_gen.wrapping_add(1);
                    guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
                    guard.hit_cache.clear();
                    visual_changed = true;
                }
                PopupSyncOutcome::Unchanged => {}
            }
        }
        visual_changed
    }

    /// Routes pointer hover at monotonic timestamp `now_us` to the active popup.
    pub fn handle_pointer_move_at(&self, x: f32, y: f32, now_us: u64) -> bool {
        self.mutate_popup_hover(|popup| popup.handle_pointer_move_at(x, y, now_us))
    }

    /// Advances the active popup's hover-corridor dwell timer at `now_us`. Returns `true` when
    /// focus or cascade state changed.
    pub fn tick_at(&self, now_us: u64) -> bool {
        self.mutate_popup_hover(|popup| popup.tick_at(now_us))
    }

    /// Remaining hover-corridor dwell budget in milliseconds at `now_us`, or `None` when idle.
    #[inline]
    pub fn dwell_remaining_ms(&self, now_us: u64) -> Option<u32> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .popup
            .as_ref()
            .and_then(|popup| popup.dwell_remaining_ms(now_us))
    }

    /// Routes pointer click to the active popup, closing it if an action or outside click occurred.
    pub fn handle_pointer_down(
        &self,
        x: f32,
        y: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.dispatch_popup_action(|popup| popup.handle_pointer_down(x, y, surface, timestamp, events))
    }

    /// Live backend-aware variant of [`Self::handle_pointer_down`].
    #[allow(clippy::too_many_arguments)]
    pub fn handle_pointer_down_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        x: f32,
        y: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let layout_gen = guard.layout_gen;
        let ActiveState { popup, hit_cache, pending_close, visual_dirty, layout_gen: lg, highlight_gen: hg } = &mut *guard;
        let Some(p) = popup.as_mut() else {
            return false;
        };
        hit_cache.sync_for_popup(p, layout_gen, backend, store);
        let keep = p.handle_pointer_down_cached(backend, store, hit_cache, x, y, surface, timestamp, events);
        if !keep {
            *popup = None;
            *pending_close = None;
        }
        *visual_dirty = true;
        *lg = lg.wrapping_add(1);
        *hg = hg.wrapping_add(1);
        hit_cache.clear();
        true
    }

    /// Routes a keyboard key to the active popup, closing on `Escape` or item activation.
    pub fn handle_key(
        &self,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.dispatch_popup_action(|popup| popup.handle_key(key, surface, timestamp, events))
    }

    /// Live backend-aware variant of [`Self::handle_key`].
    pub fn handle_key_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.dispatch_popup_action(|popup| {
            popup.handle_key_in_backend(backend, store, key, surface, timestamp, events)
        })
    }

    /// Refreshes the open popup from `store`, emitting any newly discovered `DeferredRequest`s
    /// (or closing with `WillClose`/`DidClose` if disabled/detached/`dismiss_revision` bumped).
    pub fn sync_from_store_with_events(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.sync_popup_from_store(surface, timestamp, events, |popup, s, ts, ev| {
            if popup.sync_from_store_with_events(store, s, ts, ev) {
                PopupSyncOutcome::Changed
            } else {
                PopupSyncOutcome::Closed
            }
        })
    }

    /// Live backend-aware variant of [`Self::sync_from_store_with_events`], preserving live scale
    /// factor, `MediaEnv`, `TextMeasurer`, `LeafMeasureHook`s, and trigger bounds.
    pub fn sync_from_store_in_backend<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.sync_popup_from_store(surface, timestamp, events, |popup, s, ts, ev| {
            popup.sync_from_store_in_backend_outcome(backend, store, s, ts, ev)
        })
    }

    /// Paints `popup` (primary menu panel and optional cascading submenu panel) onto `target`.
    /// For full top-layer painting including live `Preview` and `MenuAccessory` subtrees, use
    /// [`ContextMenuPaintLayer`].
    pub fn paint_popup(popup: &ContextMenuPopupState, target: &PluginCanvas<'_>) {
        Self::paint_panels_only(popup, target);
    }

    /// Paints the primary menu panel and optional cascading submenu panel onto `target`.
    pub(crate) fn paint_panels_only(popup: &ContextMenuPopupState, target: &PluginCanvas<'_>) {
        paint_panel::paint_panel(
            popup.origin_x,
            popup.origin_y,
            popup.width,
            popup.height,
            &popup.rows,
            popup.active_row,
            popup.metrics(),
            target,
        );
        if let Some(cas) = popup.cascade.as_ref() {
            paint_panel::paint_panel(
                cas.origin_x,
                cas.origin_y,
                cas.width,
                cas.height,
                &cas.rows,
                cas.active_row,
                popup.metrics(),
                target,
            );
        }
    }
}

impl CompositorTableSystem for ContextMenuSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ContextMenu::slot()
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(node) = guard.popup.as_ref().map(|p| p.node()) else {
            return;
        };
        if detached.contains(&node) {
            guard.popup = None;
            guard.pending_close = Some(node);
            guard.visual_dirty = true;
            guard.layout_gen = guard.layout_gen.wrapping_add(1);
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            guard.hit_cache.clear();
            return;
        }
        if dirty.contains(&node) {
            let alive = guard.popup.as_mut().is_some_and(|p| p.sync_from_store(store));
            guard.visual_dirty = true;
            guard.layout_gen = guard.layout_gen.wrapping_add(1);
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            guard.hit_cache.clear();
            if !alive {
                guard.popup = None;
                guard.pending_close = Some(node);
            }
        }
    }

    fn remove_node(&self, node: NodeId) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.popup.as_ref().is_some_and(|p| p.node() == node) {
            guard.popup = None;
            guard.pending_close = Some(node);
            guard.visual_dirty = true;
            guard.layout_gen = guard.layout_gen.wrapping_add(1);
            guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
            guard.hit_cache.clear();
        }
    }

    fn reset(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.popup = None;
        guard.pending_close = None;
        guard.visual_dirty = false;
        guard.layout_gen = guard.layout_gen.wrapping_add(1);
        guard.highlight_gen = guard.highlight_gen.wrapping_add(1);
        guard.hit_cache.clear();
    }
}

impl SkiaTableSystem for ContextMenuSkiaSystem {
    #[inline]
    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        // Context menus paint in a top-layer post-scene `ContextMenuPaintLayer` (never clipped
        // inside the trigger node's `PluginPictureCache`), leaving trigger content untouched.
        false
    }
}

/// Registers [`ContextMenuSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(ContextMenuSkiaSystem::new());
}

#[cfg(test)]
mod tests;
