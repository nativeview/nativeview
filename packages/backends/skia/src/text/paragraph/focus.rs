//! Focus, inline-paragraph queries, and generic [`SkiaEditHandler`] delegation for `SkiaBackend`.

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::{FocusRecoveryResult, LayoutRect};
use nativeview_layout::{
    FocusMove, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraverseFlags, StoreLayoutEngine,
};
use nativeview_store::NodeStore;
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::semantics::{is_subtree_closed_overlay, SemanticStyleOracle};

#[cfg(doc)]
use nativeview_engine::InteractionTracker;
#[cfg(doc)]
use crate::text::edit_host::SkiaEditHandler;
use crate::text::edit_host::{
    A11yEditOp, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome, EditTextExchange,
    SkiaEditCtx,
};
use crate::SkiaBackend;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FocusReconcileOutcome {
    pub dirty: [Option<NodeId>; 2],
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the currently focused [`NodeId`], if any.
    #[inline]
    pub fn focused_node(&self) -> Option<NodeId> {
        self.focused_node
    }

    /// Installs a custom [`FocusTraversalPolicy`] on this backend's scene.
    #[inline]
    pub fn set_focus_traversal_policy(&mut self, policy: Box<dyn FocusTraversalPolicy>) {
        self.layout_tree
            .scene_mut()
            .set_focus_traversal_policy(policy);
    }

    /// Computes the next focus target in `direction` under the scene's installed
    /// [`FocusTraversalPolicy`], revealing the resolved target via [`Self::scroll_into_view`]
    /// (inline paragraph bounds, live animated transforms, compositor scroll sync, and overlays)
    /// when `SCROLL_INTO_VIEW` is requested.
    pub fn traverse_focus(
        &mut self,
        store: &NodeStore,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome {
        let mut outcome = if self.frame_hooks.has_rect_overrides() {
            let hooks = &self.frame_hooks;
            self.layout_tree.scene_mut().traverse_focus_with_overrides(
                store,
                current,
                direction,
                flags.without(FocusTraverseFlags::SCROLL_INTO_VIEW),
                |id, base| hooks.resolve_transform(id, base),
                |id, base| hooks.resolve_rect(id, base),
            )
        } else {
            self.layout_tree.scene_mut().traverse_focus(
                store,
                current,
                direction,
                flags.without(FocusTraverseFlags::SCROLL_INTO_VIEW),
            )
        };
        if flags.contains(FocusTraverseFlags::SCROLL_INTO_VIEW)
            && let Some(target) = outcome.target
        {
            outcome.scrolled = self.scroll_into_view(store, target);
        }
        outcome
    }

    /// Returns `true` when any registered [`SkiaEditHandler`] owns `node_id`.
    #[inline]
    pub fn is_editable_node(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id)
            && self
                .table_registry
                .edit_handler_for(store, node_id)
                .is_some()
    }

    /// Current effective text value of an editable control `node_id`, if handled by a registered
    /// [`SkiaEditHandler`].
    #[inline]
    pub fn editable_node_value(&self, store: &NodeStore, node_id: NodeId) -> Option<String> {
        if !store.is_live(node_id) {
            return None;
        }
        self.table_registry
            .edit_handler_for(store, node_id)?
            .node_value(store, node_id)
    }

    /// Active `(anchor_byte, caret_byte)` selection on `node_id`, if focused in a registered
    /// [`SkiaEditHandler`].
    #[inline]
    pub fn editable_selection_bytes(&self, node_id: NodeId) -> Option<(usize, usize)> {
        if self.focused_node != Some(node_id) {
            return None;
        }
        self.table_registry
            .find_edit_handler(|h| h.selection_bytes(node_id))
    }

    /// Currently selected text slice of the focused editable node, if any.
    #[inline]
    pub fn focused_selected_text(&self, store: &NodeStore) -> Option<String> {
        let id = self.focused_node?;
        self.table_registry
            .edit_handler_for(store, id)?
            .selected_text(store, id)
    }

    /// Returns `true` when any registered [`SkiaEditHandler`] has an active IME preedit.
    #[inline]
    pub fn is_composing(&self) -> bool {
        self.table_registry.any_edit_handler(|h| h.is_composing())
    }

    /// Cancels any active IME composition on `node`, pushing a composition-end event into `out`.
    #[inline]
    pub fn cancel_focused_composition(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        ts: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        self.table_registry
            .any_edit_handler(|h| h.cancel_composition(node, surface_id, ts, out))
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect(&self, store: &NodeStore) -> Option<LayoutRect> {
        let id = self.focused_node?;
        let handler = self.table_registry.edit_handler_for(store, id)?;
        let visual_rect = self.visual_rect_of(store, id)?;
        handler.ime_cursor_rect(
            store,
            id,
            visual_rect,
            self.viewport.scale_factor,
            self.text_engine.as_ref(),
        )
    }

    /// Bumps `node_id`'s plugin epoch and repaints its retained chunk in place.
    pub fn invalidate_node_paint(&mut self, store: &NodeStore, node_id: NodeId) {
        self.bump_plugin_epoch(node_id);
        self.update_scene_paint_nodes(store, &[node_id]);
    }

    /// Routes a platform IME update to the focused editable control's [`SkiaEditHandler`].
    pub fn handle_focused_ime(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        event: EditImeEvent<'_>,
        events: &mut EventBatchBuf,
    ) -> EditOutcome {
        let Some(id) = self.focused_node else {
            return EditOutcome::default();
        };
        let Some(sys) = self.table_registry.edit_system_for(store, id).cloned() else {
            return EditOutcome::default();
        };
        let Some(handler) = sys.edit_handler() else {
            return EditOutcome::default();
        };
        let mut ctx = SkiaEditCtx {
            store,
            text_engine: self.text_engine.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let outcome = handler.handle_ime(&mut ctx, id, event);
        if outcome.visual_changed {
            self.invalidate_node_paint(store, id);
        }
        outcome
    }

    /// Routes a keyboard press to the focused editable control's [`SkiaEditHandler`].
    pub fn handle_focused_key(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn EditTextExchange,
        events: &mut EventBatchBuf,
    ) -> Option<EditKeyOutcome> {
        let id = self.focused_node?;
        let sys = self.table_registry.edit_system_for(store, id)?.clone();
        let handler = sys.edit_handler()?;
        let mut ctx = SkiaEditCtx {
            store,
            text_engine: self.text_engine.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let outcome = handler.handle_key(&mut ctx, id, key, clipboard);
        if matches!(outcome, EditKeyOutcome::Consumed { visual_changed: true } | EditKeyOutcome::EmitOrFallbackKeydown { visual_changed: true, .. }) {
            self.invalidate_node_paint(store, id);
        }
        Some(outcome)
    }

    /// Routes a primary pointer press on `node_id` to its [`SkiaEditHandler`] (caret placement,
    /// multi-click word/paragraph selection driven by core `click_count`, and drag-selection
    /// initiation).
    pub fn handle_focused_pointer_down(
        &mut self,
        store: &NodeStore,
        next_focus: Option<NodeId>,
        x: f32,
        y: f32,
        click_count: u32,
    ) -> bool {
        let Some(id) = self.focused_node.filter(|&fid| next_focus == Some(fid)) else {
            self.clear_focused_pointer_drag();
            self.reset_click_count();
            return false;
        };
        let Some(sys) = self.table_registry.edit_system_for(store, id).cloned() else {
            self.clear_focused_pointer_drag();
            self.reset_click_count();
            return false;
        };
        let Some(handler) = sys.edit_handler() else {
            return false;
        };
        let Some(visual_rect) = self.visual_rect_of(store, id) else {
            return false;
        };
        let changed = handler.handle_pointer_down(
            store,
            self.text_engine.as_ref(),
            id,
            x,
            y,
            visual_rect,
            click_count,
        );
        if changed {
            self.invalidate_node_paint(store, id);
        }
        changed
    }

    /// Routes pointer motion during drag-selection inside a focused editable control.
    pub fn handle_focused_pointer_move(&mut self, store: &NodeStore, x: f32) -> Option<NodeId> {
        let focused = self.focused_node;
        let changed_id = self.table_registry.find_edit_handler(|h| {
            h.handle_pointer_move(store, self.text_engine.as_ref(), focused, x, &|nid| {
                self.visual_rect_of(store, nid)
            })
        });
        if let Some(id) = changed_id {
            self.invalidate_node_paint(store, id);
        }
        changed_id
    }

    /// Clears any active drag-selection across registered [`SkiaEditHandler`]s.
    #[inline]
    pub fn clear_focused_pointer_drag(&self) {
        self.table_registry
            .for_each_edit_handler(|h| h.clear_pointer_drag());
    }

    /// Resets core multi-click tracking (on key / IME / focus change).
    #[inline]
    pub fn reset_click_count(&mut self) {
        self.layout_tree.scene_mut().interaction_tracker_mut().reset_click_count();
    }

    /// Returns `true` while any [`SkiaEditHandler`] is actively drag-selecting.
    #[inline]
    pub fn is_dragging_selection(&self) -> bool {
        self.table_registry
            .any_edit_handler(|h| h.is_dragging_selection())
    }

    /// Routes an accessibility edit action to the owning [`SkiaEditHandler`], if any.
    pub fn handle_a11y_edit(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        node: NodeId,
        op: A11yEditOp<'_>,
        events: &mut EventBatchBuf,
    ) -> Option<EditOutcome> {
        let sys = self.table_registry.edit_system_for(store, node)?.clone();
        let handler = sys.edit_handler()?;
        let mut ctx = SkiaEditCtx {
            store,
            text_engine: self.text_engine.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let outcome = handler.handle_a11y_edit(&mut ctx, node, op)?;
        if outcome.visual_changed {
            self.invalidate_node_paint(store, node);
        }
        Some(outcome)
    }

    /// Sets keyboard/editing focus to `node_id` using [`FocusModality::Programmatic`].
    pub fn set_focused_node(&mut self, store: &NodeStore, node_id: Option<NodeId>) {
        self.set_focused_node_with_modality(store, node_id, FocusModality::Programmatic);
    }

    /// Records the most recent user-initiated input modality (`Pointer` or `Keyboard`),
    /// driving `:focus-visible` for programmatic focus transitions and unmount recovery.
    #[inline]
    pub fn record_input_modality(&mut self, modality: FocusModality) {
        self.layout_tree.scene_mut().record_input_modality(modality);
    }

    /// Drains the focus transition produced by post-commit focus reconciliation:
    /// `(previous_focused, next_focused, focus_visible)`.
    #[inline]
    pub fn take_focus_transition(&mut self) -> Option<(Option<NodeId>, Option<NodeId>, bool)> {
        self.layout_tree.scene_mut().take_focus_transition()
    }

    /// Updates focus and [`InteractionTracker`] (`:focus` vs `:focus-visible`) with zero heap
    /// allocations, notifying registered edit handlers and dirtying changed nodes.
    pub fn set_focused_node_with_modality(
        &mut self,
        store: &NodeStore,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) {
        let node_id = node_id.filter(|&id| {
            store.is_live(id)
                && !self
                    .layout_tree
                    .scene()
                    .style_cascade()
                    .is_subtree_display_none(store, id)
                && !is_subtree_closed_overlay(store, id)
                && !nativeview_engine::is_subtree_disabled(store, id)
        });
        let prev = self.focused_node;
        let prev_tracker = self.layout_tree.interaction_tracker().focused();
        let prev_modality = self.layout_tree.interaction_tracker().focus_modality();
        if prev == node_id
            && prev_tracker == node_id
            && (node_id.is_none() || prev_modality == modality)
        {
            return;
        }
        if prev != node_id {
            self.focused_node = node_id;
            self.table_registry
                .for_each_edit_handler(|h| h.on_focus_changed(store, prev, node_id));
        }
        let mut dirty = [NodeId::ROOT; 4];
        let mut n = 0usize;
        let mut push_unique = |id: NodeId| {
            if n < dirty.len() && !dirty[..n].contains(&id) {
                dirty[n] = id;
                n += 1;
            }
        };
        if prev != node_id {
            if let Some(p) = prev {
                self.bump_plugin_epoch(p);
                push_unique(p);
            }
            if let Some(cur) = node_id {
                self.bump_plugin_epoch(cur);
                push_unique(cur);
            }
        }
        let change = self
            .layout_tree
            .scene_mut()
            .set_focus_in_store(store, node_id, modality);
        let relayout = change.relayout;
        for &id in change.dirty {
            push_unique(id);
        }
        if n > 0 || relayout {
            if relayout {
                self.sync_frame_hooks(store, &dirty[..n]);
                self.sync_layout_delta(store, &dirty[..n]);
            } else {
                self.sync_frame_hooks(store, &dirty[..n]);
                self.update_scene_paint_nodes(store, &dirty[..n]);
            }
        }
    }

    /// Returns the owning paragraph root for an inline node `id` (O(1) via `ParagraphStore`).
    #[inline]
    pub fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.layout_tree
            .scene()
            .paragraphs()
            .and_then(|p| p.owner_paragraph(id))
    }

    /// Returns the concatenated UTF-8 text of paragraph root `paragraph_id`.
    #[inline]
    pub fn paragraph_text<'a>(
        &'a self,
        store: &'a NodeStore,
        paragraph_id: NodeId,
    ) -> Option<&'a str> {
        self.layout_tree
            .scene()
            .paragraphs()
            .and_then(|p| p.paragraph_text_str(store, paragraph_id))
    }

    /// Computes the viewport-space visual bounding rectangle of inline node `inline_id` inside
    /// `paragraph_id` (used by AccessKit and inline focus inspection).
    pub fn inline_node_bounds(
        &self,
        store: &NodeStore,
        paragraph_id: NodeId,
        inline_id: NodeId,
    ) -> Option<LayoutRect> {
        let para_rect = self.visual_rect_of(store, paragraph_id)?;
        let (cl, ct, cr, _) = self
            .layout_tree
            .scene()
            .paragraph_content_insets(store, paragraph_id, para_rect.width);
        let content_w = (para_rect.width - cl - cr).max(0.0);
        let paras = self.layout_tree.scene().paragraphs()?;
        let view = paras.paragraph_view(store, paragraph_id)?;
        let local = self
            .text_engine
            .inline_node_bounds(&view, content_w, inline_id, store)?;
        Some(LayoutRect {
            x: para_rect.x + cl + local.x,
            y: para_rect.y + ct + local.y,
            width: local.width,
            height: local.height,
        })
    }

    /// Mirrors the commit's scene focus recovery into `focused_node` and registered edit handlers.
    pub(crate) fn apply_focus_recovery(
        &mut self,
        store: &NodeStore,
        recovery: FocusRecoveryResult,
    ) -> FocusReconcileOutcome {
        match recovery {
            FocusRecoveryResult::Moved { previous, next, .. } => {
                self.focused_node = Some(next);
                self.table_registry
                    .for_each_edit_handler(|h| h.on_focus_changed(store, previous, Some(next)));
                let prev_live = previous.filter(|&p| p != next && store.is_live(p));
                let mut hook_buf = [NodeId::ROOT; 2];
                let mut hook_len = 0;
                if let Some(p) = prev_live {
                    self.bump_plugin_epoch(p);
                    hook_buf[hook_len] = p;
                    hook_len += 1;
                }
                self.bump_plugin_epoch(next);
                hook_buf[hook_len] = next;
                hook_len += 1;
                self.sync_frame_hooks(store, &hook_buf[..hook_len]);
                FocusReconcileOutcome {
                    dirty: [prev_live, Some(next)],
                }
            }
            FocusRecoveryResult::Cleared { previous } => {
                self.focused_node = None;
                self.table_registry
                    .for_each_edit_handler(|h| h.on_focus_changed(store, Some(previous), None));
                let prev_live = store.is_live(previous).then_some(previous);
                if let Some(p) = prev_live {
                    self.bump_plugin_epoch(p);
                    self.sync_frame_hooks(store, &[p]);
                }
                FocusReconcileOutcome {
                    dirty: [prev_live, None],
                }
            }
            FocusRecoveryResult::Unchanged => {
                let Some(id) = self
                    .focused_node
                    .or_else(|| self.layout_tree.interaction_tracker().focused())
                else {
                    return FocusReconcileOutcome::default();
                };
                if self.focused_node == Some(id) && store.is_live(id) {
                    self.table_registry
                        .for_each_edit_handler(|h| h.on_commit_sync(store, id));
                }
                FocusReconcileOutcome::default()
            }
        }
    }
}
