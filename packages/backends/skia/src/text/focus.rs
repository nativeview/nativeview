//! Focus, inline-paragraph queries, and generic [`EditHandler`] delegation for `SkiaBackend`.

use std::sync::Arc;

use nativeview_abi::NodeId;
use nativeview_compositor::{EditHostBackend, RetainedTableRegistry};
use nativeview_engine::{FocusRecoveryResult, LayoutRect};
use nativeview_layout::{
    FocusMove, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraverseFlags, StoreLayoutEngine,
    TextMeasurer,
};
use nativeview_store::NodeStore;
use nativeview_tables::interaction::FocusModality;
use nativeview_engine::semantics::{is_subtree_closed_overlay, SemanticStyleOracle};

#[cfg(doc)]
use nativeview_engine::InteractionTracker;
#[cfg(doc)]
use nativeview_layout::EditHandler;
use crate::table_system::SkiaTableSystem;
use crate::SkiaBackend;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FocusReconcileOutcome {
    pub dirty: [Option<NodeId>; 2],
    pub preedit: ([NodeId; 2], usize),
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the currently focused [`NodeId`], if any.
    #[inline]
    pub fn focused_node(&self) -> Option<NodeId> { self.focused_node }

    /// Installs a custom [`FocusTraversalPolicy`] on this backend's scene.
    #[inline]
    pub fn set_focus_traversal_policy(&mut self, policy: Box<dyn FocusTraversalPolicy>) {
        self.layout_tree.scene_mut().set_focus_traversal_policy(policy);
    }

    /// Computes the next focus target in `direction` under the scene's installed
    /// [`FocusTraversalPolicy`], revealing the resolved target via [`Self::scroll_into_view`]
    /// (inline paragraph bounds, live animated transforms, compositor scroll sync, and overlays)
    /// when `SCROLL_INTO_VIEW` is requested.
    pub fn traverse_focus(
        &mut self, store: &NodeStore, current: Option<NodeId>,
        direction: FocusMove, flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome {
        let inner = flags.without(FocusTraverseFlags::SCROLL_INTO_VIEW);
        let mut outcome = if self.frame_hooks.has_rect_overrides() {
            let hooks = &self.frame_hooks;
            self.layout_tree.scene_mut().traverse_focus_with_overrides(
                store, current, direction, inner,
                |id, base| hooks.resolve_transform(id, base),
                |id, base| hooks.resolve_rect(id, base),
            )
        } else {
            self.layout_tree.scene_mut().traverse_focus(store, current, direction, inner)
        };
        if flags.contains(FocusTraverseFlags::SCROLL_INTO_VIEW) && let Some(target) = outcome.target {
            outcome.scrolled = self.scroll_into_view(store, target);
        }
        outcome
    }

    /// Bumps `node_id`'s plugin epoch and repaints its retained chunk in place.
    pub fn invalidate_node_paint(&mut self, store: &NodeStore, node_id: NodeId) {
        self.bump_plugin_epoch(node_id);
        self.update_scene_paint_nodes(store, &[node_id]);
    }

    /// Resets core multi-click tracking (on key / IME / focus change).
    #[inline]
    pub fn reset_click_count(&mut self) {
        self.layout_tree.scene_mut().interaction_tracker_mut().reset_click_count();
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
        &mut self, store: &NodeStore, node_id: Option<NodeId>, modality: FocusModality,
    ) {
        let node_id = node_id.filter(|&id| {
            store.is_live(id)
                && !self.layout_tree.scene().style_cascade().is_subtree_display_none(store, id)
                && !is_subtree_closed_overlay(store, id)
                && !nativeview_engine::is_subtree_disabled(store, id)
        });
        let prev = self.focused_node;
        let tracker = self.layout_tree.interaction_tracker();
        if prev == node_id && tracker.focused() == node_id && (node_id.is_none() || tracker.focus_modality() == modality) {
            self.drain_pending_preedit_relayout(store);
            return;
        }
        if prev != node_id {
            self.focused_node = node_id;
            self.table_registry.retained().for_each_edit_handler(|h| h.on_focus_changed(store, prev, node_id));
            self.clear_and_drain_preedit_relayout(store);
        } else {
            self.drain_pending_preedit_relayout(store);
        }
        // Every node whose interaction state flips repaints: the old and new focus and each
        // ancestor gaining or losing `:focus-within`, however deep the tree.
        let mut dirty = core::mem::take(&mut self.focus_dirty_scratch);
        dirty.clear();
        if prev != node_id {
            dirty.extend([prev, node_id].into_iter().flatten());
            self.take_edit_repaint(store, &mut dirty);
            for &id in &dirty {
                self.bump_plugin_epoch(id);
            }
        }
        let change = self.layout_tree.scene_mut().set_focus_in_store(store, node_id, modality);
        let relayout = change.relayout;
        let focus_nodes = dirty.len();
        for &id in change.dirty {
            if !dirty[..focus_nodes].contains(&id) { dirty.push(id); }
        }
        if !dirty.is_empty() || relayout {
            self.sync_frame_hooks(store, &dirty);
            if relayout { self.sync_layout_delta(store, &dirty); }
            else { self.update_scene_paint_nodes(store, &dirty); }
        }
        self.focus_dirty_scratch = dirty;
    }

    /// Returns the owning paragraph root for an inline node `id` (O(1) via `ParagraphStore`).
    #[inline]
    pub fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.layout_tree.scene().paragraphs().and_then(|p| p.owner_paragraph(id))
    }

    /// Returns the concatenated UTF-8 text of paragraph root `paragraph_id`.
    #[inline]
    pub fn paragraph_text<'a>(&'a self, store: &'a NodeStore, paragraph_id: NodeId) -> Option<&'a str> {
        self.layout_tree.scene().paragraphs().and_then(|p| p.paragraph_text_str(store, paragraph_id))
    }

    /// Computes the viewport-space visual bounding rectangle of inline node `inline_id` inside
    /// `paragraph_id` (used by AccessKit and inline focus inspection).
    pub fn inline_node_bounds(&self, store: &NodeStore, paragraph_id: NodeId, inline_id: NodeId) -> Option<LayoutRect> {
        let para_rect = self.visual_rect_of(store, paragraph_id)?;
        let (cl, ct, cr, _) = self.layout_tree.scene().paragraph_content_insets(store, paragraph_id, para_rect.width);
        let view = self.layout_tree.scene().paragraphs()?.paragraph_view(store, paragraph_id)?;
        let local = self.text_engine.inline_node_bounds(&view, (para_rect.width - cl - cr).max(0.0), inline_id, store)?;
        Some(LayoutRect { x: para_rect.x + cl + local.x, y: para_rect.y + ct + local.y, width: local.width, height: local.height })
    }

    /// Adds the nodes that edit handlers want painted again besides the focused one.
    fn take_edit_repaint(&self, store: &NodeStore, dirty: &mut Vec<NodeId>) {
        self.table_registry.retained().for_each_edit_handler(|h| {
            h.take_repaint(&mut |id| if store.is_live(id) && !dirty.contains(&id) { dirty.push(id) });
        });
    }

    /// After the commit's focus recovery: `dirty` gets what the edit handlers changed.
    pub(crate) fn sync_edit_repaint(&mut self, store: &NodeStore, dirty: &mut Vec<NodeId>) {
        let known = dirty.len();
        self.take_edit_repaint(store, dirty);
        for &id in &dirty[known..] {
            self.bump_plugin_epoch(id);
        }
    }

    /// Mirrors the commit's scene focus recovery into `focused_node` and registered edit handlers.
    /// Preedit relayout nodes are returned rather than laid out immediately so `SkiaBackend::commit`
    /// can finish `sync_scene_for_commit` with intact `changed_rects()` before running preedit relayout.
    pub(crate) fn apply_focus_recovery(&mut self, store: &NodeStore, recovery: FocusRecoveryResult) -> FocusReconcileOutcome {
        match recovery {
            FocusRecoveryResult::Moved { previous, next, .. } => {
                self.focused_node = Some(next);
                self.table_registry.retained().for_each_edit_handler(|h| h.on_focus_changed(store, previous, Some(next)));
                let preedit = self.collect_preedit_relayout(true);
                let prev_live = previous.filter(|&p| p != next && store.is_live(p));
                let (mut hook_buf, mut hook_len) = ([NodeId::ROOT; 2], 0);
                for id in [prev_live, Some(next)].into_iter().flatten() {
                    self.bump_plugin_epoch(id);
                    hook_buf[hook_len] = id;
                    hook_len += 1;
                }
                self.sync_frame_hooks(store, &hook_buf[..hook_len]);
                FocusReconcileOutcome { dirty: [prev_live, Some(next)], preedit }
            }
            FocusRecoveryResult::Cleared { previous } => {
                self.focused_node = None;
                self.table_registry.retained().for_each_edit_handler(|h| h.on_focus_changed(store, Some(previous), None));
                let preedit = self.collect_preedit_relayout(true);
                let prev_live = store.is_live(previous).then_some(previous);
                if let Some(p) = prev_live {
                    self.bump_plugin_epoch(p);
                    self.sync_frame_hooks(store, &[p]);
                }
                FocusReconcileOutcome { dirty: [prev_live, None], preedit }
            }
            FocusRecoveryResult::Unchanged => {
                if let Some(id) = self.focused_node.or_else(|| self.layout_tree.interaction_tracker().focused())
                    && self.focused_node == Some(id)
                    && store.is_live(id)
                {
                    self.table_registry.retained().for_each_edit_handler(|h| h.on_commit_sync(store, id));
                }
                let stale = self.preedit_measure.active_node().is_some_and(|active| {
                    !self.table_registry.retained().any_edit_handler(|h| h.is_composing())
                        || !store.is_live(active)
                });
                FocusReconcileOutcome { dirty: [None, None], preedit: self.collect_preedit_relayout(stale) }
            }
        }
    }

    fn collect_preedit_relayout(&self, clear: bool) -> ([NodeId; 2], usize) {
        if clear {
            self.preedit_measure.collect_clear_and_pending()
        } else if let Some(id) = self.preedit_measure.take_pending_relayout() {
            ([id, NodeId::ROOT], 1)
        } else {
            ([NodeId::ROOT; 2], 0)
        }
    }

    /// Drains any pending preedit relayout marker left by an `&self` composition cancel.
    pub(crate) fn drain_pending_preedit_relayout(&mut self, store: &NodeStore) {
        if let Some(pending) = self.preedit_measure.take_pending_relayout() {
            self.relayout_preedit_nodes(store, &[pending]);
        }
    }

    fn clear_and_drain_preedit_relayout(&mut self, store: &NodeStore) {
        let (nodes, n) = self.preedit_measure.collect_clear_and_pending();
        if n > 0 { self.relayout_preedit_nodes(store, &nodes[..n]); }
    }

    /// Re-measures and relays out `nodes` whose live IME preedit text changed outside `NodeStore`.
    pub(crate) fn relayout_preedit_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        let (dirty, n) = nativeview_compositor::relayout_preedit_in_scene(self.layout_tree.scene_mut(), store, nodes);
        if n > 0 { self.sync_layout_delta(store, &dirty[..n]); }
    }
}

impl<L: StoreLayoutEngine> EditHostBackend for SkiaBackend<L> {
    type System = Arc<dyn SkiaTableSystem>;

    #[inline]
    fn edit_focused_node(&self) -> Option<NodeId> {
        self.focused_node
    }

    #[inline]
    fn edit_table_registry(&self) -> &RetainedTableRegistry<Self::System> {
        self.table_registry.retained()
    }

    #[inline]
    fn edit_text_measurer(&self) -> &dyn TextMeasurer {
        self.text_engine.as_ref()
    }

    #[inline]
    fn edit_scale_factor(&self) -> f32 {
        self.viewport.scale_factor
    }

    #[inline]
    fn edit_visual_rect_of(&self, store: &NodeStore, node: NodeId) -> Option<LayoutRect> {
        self.visual_rect_of(store, node)
    }

    #[inline]
    fn invalidate_edit_node_paint(&mut self, store: &NodeStore, node: NodeId) {
        self.invalidate_node_paint(store, node);
    }

    fn on_edit_ime_state_changed(&mut self, store: &NodeStore, target_node: NodeId, preedit: Option<(&str, usize)>) {
        let (nodes, n) = self.preedit_measure.collect_ime_change(target_node, preedit);
        if n > 0 { self.relayout_preedit_nodes(store, &nodes[..n]); }
    }

    fn clear_edit_ime_preedit(&self, _node: NodeId) {
        let _ = self.preedit_measure.clear_and_mark_relayout();
    }
}
