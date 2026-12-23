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
mod overlay;
mod paint_extras;
pub mod state;

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    PluginCanvas, PluginTextStyle, SkiaPaintPhase, SkiaTableRegistry, SkiaTableSystem, to_skia_color,
};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_corner_radius, menu_destructive_color,
    menu_disabled_alpha, menu_hover_bg_color, menu_padding_x, menu_separator_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{
    ContextMenu, ContextMenuEventBufExt, MenuItemState, MenuPopup, MenuRowKind,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::Interaction;
use skia_safe::{Paint, PaintStyle, RRect, Rect};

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
        let Some(popup) =
            ContextMenuPopupState::open(store, node, x, y, view_w, view_h, surface, timestamp, events)
        else {
            return false;
        };
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.popup = Some(popup);
        guard.pending_close = None;
        guard.visual_dirty = true;
        true
    }

    /// Walks `target` and its ancestors in `store` for the nearest node carrying `nv.context_menu`
    /// and opens its popup at `(x, y)`. Stops and returns `false` if a closer ancestor listens to
    /// `InteractionEvent::ContextMenu` without a `ContextMenu` row (preserving Custom mode).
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
    ) -> bool {
        let mut cur = target;
        for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
            if !store.is_live(cur) {
                break;
            }
            if store.try_row::<ContextMenu>(cur).is_some() {
                return self.open(store, cur, x, y, view_w, view_h, surface, timestamp, events);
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

    /// Routes pointer hover to the active popup.
    pub fn handle_pointer_move(&self, x: f32, y: f32) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard
            .popup
            .as_mut()
            .is_some_and(|popup| popup.handle_pointer_move(x, y));
        if changed {
            guard.visual_dirty = true;
        }
        changed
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
        Self::paint_panel(
            popup.origin_x,
            popup.origin_y,
            popup.width,
            popup.height,
            &popup.rows,
            popup.active_row,
            target,
        );
        if let Some(cas) = popup.cascade.as_ref() {
            Self::paint_panel(
                cas.origin_x,
                cas.origin_y,
                cas.width,
                cas.height,
                &cas.rows,
                cas.active_row,
                target,
            );
        }
    }

    fn paint_panel(
        ox: f32,
        oy: f32,
        width: f32,
        height: f32,
        rows: &[SkiaMenuRow],
        active_row: Option<usize>,
        target: &PluginCanvas<'_>,
    ) {
        let is_dark = target.is_dark_color_scheme();
        let bg = menu_bg_color(is_dark);
        let border = menu_border_color(is_dark);
        let text = menu_text_color(is_dark);
        let subtitle = menu_subtitle_color(is_dark);
        let hover_bg = menu_hover_bg_color(is_dark);
        let destructive = menu_destructive_color(is_dark);
        let sep = menu_separator_color(is_dark);
        let radius = menu_corner_radius();
        let pad_x = menu_padding_x();

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let rect = Rect::from_xywh(ox, oy, width, height);
        let rrect = RRect::new_rect_xy(rect, radius, radius);

        // Surface fill and 1px border.
        paint.set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
        canvas.draw_rrect(rrect, &paint);
        paint
            .set_style(PaintStyle::Stroke)
            .set_stroke_width(1.0)
            .set_color(to_skia_color(border));
        canvas.draw_rrect(
            RRect::new_rect_xy(
                Rect::from_xywh(ox + 0.5, oy + 0.5, width - 1.0, height - 1.0),
                (radius - 0.5).max(0.0),
                (radius - 0.5).max(0.0),
            ),
            &paint,
        );

        for (idx, row) in rows.iter().enumerate() {
            let ry = oy + row.y;
            let is_active = active_row == Some(idx);
            if is_active && row.kind.is_interactive() {
                paint.set_style(PaintStyle::Fill).set_color(to_skia_color(hover_bg));
                let hr = RRect::new_rect_xy(
                    Rect::from_xywh(
                        ox + 4.0,
                        ry + 1.0,
                        (width - 8.0).max(0.0),
                        (row.height - 2.0).max(0.0),
                    ),
                    6.0,
                    6.0,
                );
                canvas.draw_rrect(hr, &paint);
            }
            match &row.kind {
                MenuRowKind::Header(title) => {
                    let st = PluginTextStyle {
                        font_size: 12.0,
                        font_weight: 600,
                        color: subtitle,
                        monospace: false,
                    };
                    target.draw_text(title, ox + pad_x, ry + 5.0, st);
                }
                MenuRowKind::Back => {
                    let st = PluginTextStyle {
                        font_size: 13.0,
                        font_weight: 600,
                        color: text,
                        monospace: false,
                    };
                    target.draw_text("\u{2039} Back", ox + pad_x, ry + 7.0, st);
                }
                MenuRowKind::Separator => {
                    let sy = ry + row.height * 0.5;
                    paint
                        .set_style(PaintStyle::Stroke)
                        .set_stroke_width(1.0)
                        .set_color(to_skia_color(sep));
                    canvas.draw_line(
                        (ox + 8.0, sy),
                        (ox + (width - 8.0).max(8.0), sy),
                        &paint,
                    );
                }
                MenuRowKind::Action {
                    title,
                    subtitle: sub,
                    attributes,
                    state,
                    ..
                } => {
                    let disabled = attributes.is_disabled();
                    if disabled {
                        canvas.save_layer_alpha_f(None, menu_disabled_alpha());
                    }
                    let fg = if attributes.is_destructive() {
                        destructive
                    } else {
                        text
                    };
                    let check = match state {
                        MenuItemState::On => "\u{2713}",
                        MenuItemState::Mixed => "\u{2212}",
                        MenuItemState::Off => "",
                    };
                    let label_st = PluginTextStyle {
                        font_size: 14.0,
                        font_weight: 400,
                        color: fg,
                        monospace: false,
                    };
                    if !check.is_empty() {
                        target.draw_text(check, ox + pad_x, ry + 7.0, label_st);
                    }
                    let text_x = ox + pad_x + 18.0;
                    target.draw_text(title, text_x, ry + 7.0, label_st);
                    if let Some(sub_str) = sub {
                        let sub_st = PluginTextStyle {
                            font_size: 11.5,
                            font_weight: 400,
                            color: subtitle,
                            monospace: false,
                        };
                        target.draw_text(sub_str, text_x, ry + 24.0, sub_st);
                    }
                    if disabled {
                        canvas.restore();
                    }
                }
                MenuRowKind::Submenu {
                    title, destructive: is_destr, ..
                } => {
                    let fg = if *is_destr { destructive } else { text };
                    let st = PluginTextStyle {
                        font_size: 14.0,
                        font_weight: 400,
                        color: fg,
                        monospace: false,
                    };
                    target.draw_text(title, ox + pad_x + 18.0, ry + 7.0, st);
                    target.draw_text(
                        "\u{25B8}",
                        ox + (width - pad_x - 10.0).max(pad_x),
                        ry + 7.0,
                        st,
                    );
                }
                MenuRowKind::Deferred { .. } => {
                    let st = PluginTextStyle {
                        font_size: 13.0,
                        font_weight: 400,
                        color: subtitle,
                        monospace: false,
                    };
                    target.draw_text("Loading\u{2026}", ox + pad_x + 18.0, ry + 7.0, st);
                }
            }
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
