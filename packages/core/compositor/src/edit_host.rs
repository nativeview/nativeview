//! Shared focused-control [`EditHandler`] dispatch host ([`RetainedEditHost`]) for retained
//! compositor backends (`SkiaBackend`, `TuiBackend`, and custom renderers).
//!
//! A backend implements the six hooks of [`EditHostBackend`] and gets every [`RetainedEditHost`]
//! method: key, IME, paste, pointer caret/drag-selection, and accessibility edit dispatch, all
//! without allocating.

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome, TextMeasurer,
};
use nativeview_store::NodeStore;

#[cfg(doc)]
use nativeview_layout::EditHandler;

use crate::table_registry::{CompositorTableSystem, RetainedTableRegistry};

/// What [`RetainedEditHost`] needs from a backend. Callers use [`RetainedEditHost`] instead.
pub trait EditHostBackend {
    /// Plugin entry type stored in this backend's [`RetainedTableRegistry`].
    type System: CompositorTableSystem;

    /// Currently focused [`NodeId`], if any.
    fn edit_focused_node(&self) -> Option<NodeId>;

    /// Underlying [`RetainedTableRegistry`] storing registered plugins and [`EditHandler`]s.
    fn edit_table_registry(&self) -> &RetainedTableRegistry<Self::System>;

    /// Text measurer used for caret placement, hit-testing, and IME cursor geometry.
    fn edit_text_measurer(&self) -> &dyn TextMeasurer;

    /// Logical viewport scale factor.
    fn edit_scale_factor(&self) -> f32;

    /// Viewport-space visual rectangle of `node` (incorporating scroll/transform overrides).
    fn edit_visual_rect_of(&self, store: &NodeStore, node: NodeId) -> Option<LayoutRect>;

    /// Invalidates cached paint state for `node` after an edit visually mutated it.
    fn invalidate_edit_node_paint(&mut self, store: &NodeStore, node: NodeId);

    /// Notifies the backend when live IME preedit state changes on `target_node` (or is cleared),
    /// allowing intrinsic leaf measurement to include active preedit text and relayout if wrapping
    /// changes the field's height.
    #[inline]
    fn on_edit_ime_state_changed(
        &mut self,
        _store: &NodeStore,
        _target_node: NodeId,
        _preedit: Option<(&str, usize)>,
    ) {
    }

    /// Clears any cached IME preedit measurement state when composition is cancelled via `&self`.
    #[inline]
    fn clear_edit_ime_preedit(&self, _node: NodeId) {}
}

/// Repaints what a control changed besides itself.
fn repaint_others<B: EditHostBackend + ?Sized>(host: &mut B, store: &NodeStore) {
    let mut others = Vec::new();
    host.edit_table_registry()
        .for_each_edit_handler(|h| h.take_repaint(&mut |node| others.push(node)));
    for node in others {
        if store.is_live(node) {
            host.invalidate_edit_node_paint(store, node);
        }
    }
}

/// Focused-control [`EditHandler`] host shared across retained compositor backends.
pub trait RetainedEditHost: EditHostBackend {
    /// Returns `true` when `node_id` is live and owned by a registered [`EditHandler`].
    #[inline]
    fn is_editable_node(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id)
            && self
                .edit_table_registry()
                .edit_handler_for(store, node_id)
                .is_some()
    }

    /// Current effective text value of an editable control `node_id`, if handled by a registered
    /// [`EditHandler`].
    #[inline]
    fn editable_node_value(&self, store: &NodeStore, node_id: NodeId) -> Option<String> {
        store
            .is_live(node_id)
            .then(|| {
                self.edit_table_registry()
                    .edit_handler_for(store, node_id)?
                    .node_value(store, node_id)
            })
            .flatten()
    }

    /// Active `(anchor_byte, caret_byte)` selection on `node_id`, if focused in a registered
    /// [`EditHandler`].
    #[inline]
    fn editable_selection_bytes(&self, node_id: NodeId) -> Option<(usize, usize)> {
        (self.edit_focused_node() == Some(node_id))
            .then(|| {
                self.edit_table_registry()
                    .find_edit_handler(|h| h.selection_bytes(node_id))
            })
            .flatten()
    }

    /// Currently selected text slice of the focused editable node, if any.
    #[inline]
    fn focused_selected_text(&self, store: &NodeStore) -> Option<String> {
        let id = self.edit_focused_node()?;
        self.edit_table_registry()
            .edit_handler_for(store, id)?
            .selected_text(store, id)
    }

    /// Returns `true` when any registered [`EditHandler`] has an active IME preedit.
    #[inline]
    fn is_composing(&self) -> bool {
        self.edit_table_registry()
            .any_edit_handler(|h| h.is_composing())
    }

    /// Cancels any active IME composition on `node`, pushing a composition-end event into `out`.
    #[inline]
    fn cancel_focused_composition(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        ts: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        let cancelled = self
            .edit_table_registry()
            .any_edit_handler(|h| h.cancel_composition(node, surface_id, ts, out));
        if cancelled {
            self.clear_edit_ime_preedit(node);
        }
        cancelled
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    fn ime_cursor_rect(&self, store: &NodeStore) -> Option<LayoutRect> {
        let id = self.edit_focused_node()?;
        let handler = self.edit_table_registry().edit_handler_for(store, id)?;
        let visual_rect = self.edit_visual_rect_of(store, handler.caret_node(id)?)?;
        handler.ime_cursor_rect(
            store,
            id,
            visual_rect,
            self.edit_scale_factor(),
            self.edit_text_measurer(),
        )
    }

    /// Emits any pending host-computed geometry events (such as caret/selection bounding rects)
    /// across registered [`EditHandler`]s into `out`. Returns `true` if any event was pushed.
    fn sync_edit_geometry_events(
        &self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        let before = out.len();
        let focused = self.edit_focused_node();
        let scale = self.edit_scale_factor();
        let measurer = self.edit_text_measurer();
        self.edit_table_registry().for_each_edit_handler(|handler| {
            handler.sync_geometry_events(
                store,
                focused,
                &|node| self.edit_visual_rect_of(store, node),
                scale,
                measurer,
                surface_id,
                timestamp,
                out,
            );
        });
        out.len() > before
    }

    /// Routes a platform IME update to the focused editable control's [`EditHandler`].
    fn handle_focused_ime(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        event: EditImeEvent<'_>,
        events: &mut EventBatchBuf,
    ) -> EditOutcome {
        let Some(id) = self.edit_focused_node() else {
            return EditOutcome::default();
        };
        let out = {
            let mut ctx = EditCtx {
                store,
                text_measurer: self.edit_text_measurer(),
                surface_id,
                timestamp,
                scale_factor: self.edit_scale_factor(),
                events,
                rect_of: &|node| self.edit_visual_rect_of(store, node),
            };
            self.edit_table_registry()
                .dispatch_edit_ime(&mut ctx, id, event)
        };
        if out.handled {
            let target_node = self
                .edit_table_registry()
                .edit_handler_for(store, id)
                .and_then(|h| h.caret_node(id))
                .unwrap_or(id);
            match event {
                EditImeEvent::Preedit { text, .. } if !text.is_empty() && self.is_composing() => {
                    let caret_byte = self
                        .edit_table_registry()
                        .find_edit_handler(|h| h.selection_bytes(target_node))
                        .map_or(usize::MAX, |(_, caret)| caret);
                    self.on_edit_ime_state_changed(store, target_node, Some((text, caret_byte)));
                }
                EditImeEvent::Preedit { .. }
                | EditImeEvent::Commit(_)
                | EditImeEvent::Disabled => {
                    self.on_edit_ime_state_changed(store, target_node, None);
                }
                EditImeEvent::Enabled => {}
            }
        }
        if out.visual_changed {
            self.invalidate_edit_node_paint(store, id);
            repaint_others(self, store);
        }
        out
    }

    /// Routes a keyboard press to the focused editable control's [`EditHandler`].
    fn handle_focused_key(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
        events: &mut EventBatchBuf,
    ) -> Option<EditKeyOutcome> {
        let id = self.edit_focused_node()?;
        let visual_rect = self.edit_visual_rect_of(store, id).unwrap_or_default();
        let (out, dirty) = {
            let mut ctx = EditCtx {
                store,
                text_measurer: self.edit_text_measurer(),
                surface_id,
                timestamp,
                scale_factor: self.edit_scale_factor(),
                events,
                rect_of: &|node| self.edit_visual_rect_of(store, node),
            };
            self.edit_table_registry().dispatch_edit_key(
                &mut ctx,
                id,
                visual_rect,
                key,
                clipboard,
            )?
        };
        if dirty {
            self.invalidate_edit_node_paint(store, id);
            repaint_others(self, store);
        }
        Some(out)
    }

    /// Routes bracketed or direct paste text into the focused editable control's [`EditHandler`]
    /// without mutating the clipboard buffer.
    fn handle_focused_paste(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        text: &str,
        events: &mut EventBatchBuf,
    ) -> EditOutcome {
        let Some(id) = self.edit_focused_node() else {
            return EditOutcome::default();
        };
        self.handle_a11y_edit(
            store,
            surface_id,
            timestamp,
            id,
            A11yEditOp::ReplaceSelectedText(text),
            events,
        )
        .unwrap_or_default()
    }

    /// Routes a primary pointer press on `next_focus` to its [`EditHandler`] (caret placement,
    /// multi-click word/paragraph selection driven by core `click_count`, and drag-selection
    /// initiation).
    #[allow(clippy::too_many_arguments)]
    fn handle_focused_pointer_down(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        next_focus: Option<NodeId>,
        x: f32,
        y: f32,
        click_count: u32,
        events: &mut EventBatchBuf,
    ) -> bool {
        let Some(id) = self
            .edit_focused_node()
            .filter(|&fid| next_focus == Some(fid))
        else {
            self.clear_focused_pointer_drag();
            return false;
        };
        let changed = {
            let reg = self.edit_table_registry();
            let Some(handler) = reg.edit_handler_for(store, id) else {
                self.clear_focused_pointer_drag();
                return false;
            };
            let Some(visual_rect) = self.edit_visual_rect_of(store, id) else {
                return false;
            };
            let mut ctx = EditCtx {
                store,
                text_measurer: self.edit_text_measurer(),
                surface_id,
                timestamp,
                scale_factor: self.edit_scale_factor(),
                events,
                rect_of: &|node| self.edit_visual_rect_of(store, node),
            };
            handler.handle_pointer_down(&mut ctx, id, x, y, visual_rect, click_count)
        };
        if changed {
            self.invalidate_edit_node_paint(store, id);
            repaint_others(self, store);
        }
        changed
    }

    /// Routes pointer motion during drag-selection inside a focused editable control.
    #[allow(clippy::too_many_arguments)]
    fn handle_focused_pointer_move(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        events: &mut EventBatchBuf,
    ) -> Option<NodeId> {
        let changed_id = {
            let focused = self.edit_focused_node();
            let visual_rect = focused.and_then(|nid| self.edit_visual_rect_of(store, nid));
            let mut ctx = EditCtx {
                store,
                text_measurer: self.edit_text_measurer(),
                surface_id,
                timestamp,
                scale_factor: self.edit_scale_factor(),
                events,
                rect_of: &|node| self.edit_visual_rect_of(store, node),
            };
            self.edit_table_registry()
                .find_edit_handler(|h| h.handle_pointer_move(&mut ctx, focused, x, y, visual_rect))
        };
        if let Some(id) = changed_id {
            self.invalidate_edit_node_paint(store, id);
            repaint_others(self, store);
        }
        changed_id
    }

    /// Clears any active pointer drag-selection across registered [`EditHandler`]s.
    #[inline]
    fn clear_focused_pointer_drag(&self) {
        self.edit_table_registry()
            .for_each_edit_handler(|h| h.clear_pointer_drag());
    }

    /// Returns `true` while any [`EditHandler`] is actively drag-selecting.
    #[inline]
    fn is_dragging_selection(&self) -> bool {
        self.edit_table_registry()
            .any_edit_handler(|h| h.is_dragging_selection())
    }

    /// Returns `true` when the focused editable control `node_id` requests blurring after submit.
    #[inline]
    fn should_blur_after_submit(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id)
            && self
                .edit_table_registry()
                .should_blur_after_submit(store, node_id)
    }

    /// Routes an accessibility edit action to the owning [`EditHandler`], if any.
    fn handle_a11y_edit(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        node: NodeId,
        op: A11yEditOp<'_>,
        events: &mut EventBatchBuf,
    ) -> Option<EditOutcome> {
        let out = {
            let mut ctx = EditCtx {
                store,
                text_measurer: self.edit_text_measurer(),
                surface_id,
                timestamp,
                scale_factor: self.edit_scale_factor(),
                events,
                rect_of: &|node| self.edit_visual_rect_of(store, node),
            };
            self.edit_table_registry()
                .dispatch_a11y_edit(&mut ctx, node, op)?
        };
        if out.visual_changed {
            self.invalidate_edit_node_paint(store, node);
            repaint_others(self, store);
        }
        Some(out)
    }
}

impl<B: EditHostBackend + ?Sized> RetainedEditHost for B {}

#[cfg(test)]
#[path = "edit_host_tests.rs"]
mod tests;
