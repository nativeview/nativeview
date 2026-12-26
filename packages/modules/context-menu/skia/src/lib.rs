//! Skia adapter for `nativeview-context-menu` (`SkiaTableSystem`).
//!
//! Renders an interactive popup menu surface via Skia when a [`ContextMenu`] node is active,
//! supporting rounded chrome, tri-state checkmarks, destructive red items, nested submenus,
//! inline sections, separator lines, live deferred item updates, pointer hit-testing, and
//! keyboard navigation. Defers cleanly (`return false`) when closed so host node content and
//! children render untouched.

#![warn(missing_docs)]

pub mod cascade;
mod layout;
mod placement;
mod overlay;
mod paint_extras;
mod paint_panel;
pub mod state;

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, InteractionEvent, ScrubTarget, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    PluginCanvas, SkiaPaintPhase, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_context_menu::{ContextMenu, ContextMenuEventBufExt, MenuPopup};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::Interaction;

pub use cascade::CascadePanel;
pub use overlay::ContextMenuPaintLayer;
pub use state::{
    ContextMenuHit, ContextMenuPopupState, PlacedAccessory, PlacedChildHit, PlacedPreview,
    SkiaMenuRow,
};

#[derive(Debug, Default)]
struct ActiveState {
    popup: Option<ContextMenuPopupState>,
    pending_close: Option<NodeId>,
    visual_dirty: bool,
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
        true
    }

    /// Walks `target` and its ancestors in `store` for the nearest node carrying `nv.context_menu`
    /// and opens its popup at `(x, y)`. Stops and returns `false` if a closer ancestor listens to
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
        let mut cur = target;
        for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
            if !store.is_live(cur) {
                break;
            }
            if store.try_row::<ContextMenu>(cur).is_some() {
                let popup = ContextMenuPopupState::open(store, cur, x, y, view_w, view_h, surface, timestamp, events)
                    .map(|popup| if touch { popup.for_touch(store) } else { popup });
                return self.show(popup);
            }
            if store
                .try_row::<Interaction>(cur)
                .is_some_and(|i| i.listeners().contains(InteractionEvent::ContextMenu))
            {
                return false;
            }
            let Some(parent) = store.parent(cur) else {
                break;
            };
            if parent == cur {
                break;
            }
            cur = parent;
        }
        false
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
        if let Some(ev) = events {
            ev.push_context_menu_will_close(surface, popup.node(), timestamp);
            ev.push_context_menu_did_close(surface, popup.node(), timestamp);
        }
        true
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

    /// Routes pointer hover to the active popup.
    pub fn handle_pointer_move(&self, x: f32, y: f32) -> bool {
        self.handle_pointer_move_at(x, y, 0)
    }

    /// Routes pointer hover at monotonic timestamp `now_us` to the active popup.
    pub fn handle_pointer_move_at(&self, x: f32, y: f32, now_us: u64) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard
            .popup
            .as_mut()
            .is_some_and(|popup| popup.handle_pointer_move_at(x, y, now_us));
        if changed {
            guard.visual_dirty = true;
        }
        changed
    }

    /// Advances the active popup's hover-corridor dwell timer at `now_us`. Returns `true` when
    /// focus or cascade state changed.
    pub fn tick_at(&self, now_us: u64) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard
            .popup
            .as_mut()
            .is_some_and(|popup| popup.tick_at(now_us));
        if changed {
            guard.visual_dirty = true;
        }
        changed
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
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(popup) = guard.popup.as_mut() else {
            return false;
        };
        let keep = popup.handle_pointer_down(x, y, surface, timestamp, events);
        if !keep {
            guard.popup = None;
            guard.pending_close = None;
        }
        guard.visual_dirty = true;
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
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(popup) = guard.popup.as_mut() else {
            return false;
        };
        let keep = popup.handle_key(key, surface, timestamp, events);
        if !keep {
            guard.popup = None;
            guard.pending_close = None;
        }
        guard.visual_dirty = true;
        true
    }

    /// Refreshes the open popup from `store`, emitting any newly discovered `DeferredRequest`s
    /// (or closing with `WillClose`/`DidClose` if disabled/detached/`dismiss_revision` bumped).
    /// Returns `true` when overlay visuals changed (opened/updated/closed).
    pub fn sync_from_store_with_events(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut visual_changed = std::mem::take(&mut guard.visual_dirty);
        if let Some(closed_node) = guard.pending_close.take() {
            events.push_context_menu_will_close(surface, closed_node, timestamp);
            events.push_context_menu_did_close(surface, closed_node, timestamp);
            visual_changed = true;
        }
        if let Some(popup) = guard.popup.as_mut() {
            if !popup.sync_from_store_with_events(store, surface, timestamp, events) {
                guard.popup = None;
            }
            visual_changed = true;
        }
        visual_changed
    }

    /// Paints `popup` (including optional preview, accessories, and cascading submenu panel) onto
    /// `target` matching [`ContextMenuPopupState::hit_test_stack`].
    pub fn paint_popup(popup: &ContextMenuPopupState, target: &PluginCanvas<'_>) {
        Self::paint_popup_in_store(None, popup, target);
    }

    /// Paints `popup` alongside its live `store` preview and accessory subtrees onto `target`.
    pub fn paint_popup_in_store(
        store: Option<&NodeStore>,
        popup: &ContextMenuPopupState,
        target: &PluginCanvas<'_>,
    ) {
        if let Some(pv) = popup.preview.as_ref() {
            paint_extras::paint_preview(store, pv, target);
        }
        for acc in &popup.accessories {
            paint_extras::paint_accessory(store, acc, target);
        }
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
            popup.is_rtl(),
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
                popup.is_rtl(),
                target,
            );
        }
    }
}

impl SkiaTableSystem for ContextMenuSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ContextMenu::slot()
    }

    #[inline]
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

    #[inline]
    fn composites_src_over(&self) -> bool {
        true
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
            return;
        }
        if dirty.contains(&node) {
            let alive = guard.popup.as_mut().is_some_and(|p| p.sync_from_store(store));
            guard.visual_dirty = true;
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
        }
    }

    fn reset(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.popup = None;
        guard.pending_close = None;
        guard.visual_dirty = false;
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
