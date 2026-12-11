//! Generic focused-control [`EditHandler`] dispatch and [`CompositorFrameHook`] animation stepping
//! on [`TuiBackend`].

use nativeview_abi::{EventBatchBuf, FocusMove, InteractionEvent, NodeId, SurfaceId, TimestampUs};
use nativeview_compositor::{SceneSyncEnv, SyncCommitParams};
use nativeview_engine::ext::input::pointer_norm_owner;
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    FocusTraverseFlags, StoreLayoutEngine,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::FocusModality;

use crate::table_system::node_content_rect;
use crate::units::CellRect;
use crate::TuiBackend;

impl<L: StoreLayoutEngine> TuiBackend<L> {
    pub(crate) fn notify_focus_transition(&mut self, store: &NodeStore, prev: Option<NodeId>) {
        if prev != self.focused_node {
            self.table_registry
                .for_each_edit_handler(|h| h.on_focus_changed(store, prev, self.focused_node));
            for id in [prev, self.focused_node].into_iter().flatten() {
                self.bump_plugin_epoch(id);
            }
        }
    }

    /// Traverses keyboard focus (`Tab` / `Shift+Tab`), updates focus state rules and compositor
    /// focus rings, scrolls the newly focused node into view, and repaints.
    pub fn traverse_focus(&mut self, store: &NodeStore, direction: FocusMove) -> Option<NodeId> {
        let prev = self.focused_node;
        let current = self.layout_scene.interaction_tracker().focused();
        let outcome = self.layout_scene.traverse_focus(
            store,
            current,
            direction,
            FocusTraverseFlags::SCROLL_INTO_VIEW,
        );
        let change = self
            .layout_scene
            .set_focus_in_store(store, outcome.target, FocusModality::Keyboard);
        let relayout = change.relayout;
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        self.notify_focus_transition(store, prev);
        if outcome.scrolled {
            let env = SceneSyncEnv {
                store,
                layout_scene: &self.layout_scene,
                focused_node: self.focused_node,
                frame_hooks: &self.frame_hooks,
                plugins: &self.table_registry,
                plugin_epochs: &self.plugin_epochs,
                base_plugin_epoch: self.base_plugin_epoch,
            };
            for &sid in self.layout_scene.last_focus_scroll_dirty() {
                let (sx, sy) = self.layout_scene.scroll_offset(sid);
                let _ = self.compositor.update_scroll(&env, sid, sx, sy);
            }
        }
        self.sync_interaction_state(store, relayout);
        self.focused_node
    }

    /// Sets explicit focus on `target` (e.g. on mouse press), syncing state rules and repainting.
    pub fn set_focus(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
        modality: FocusModality,
    ) {
        let prev = self.focused_node;
        let relayout = self
            .layout_scene
            .set_focus_in_store(store, target, modality)
            .relayout;
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        self.notify_focus_transition(store, prev);
        self.sync_interaction_state(store, relayout);
    }

    /// Syncs interaction pseudo-state changes (`:hover` / `:active` / `:focus` / pointer scroll)
    /// into the retained [`CompositorScene`] incrementally and repaints `buffer.curr`.
    pub fn sync_interaction_state(&mut self, store: &NodeStore, layout_ran: bool) {
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        let mut dirty_nodes = std::mem::take(&mut self.plugin_dirty_scratch);
        dirty_nodes.clear();
        dirty_nodes.extend_from_slice(self.layout_scene.interaction_tracker().last_dirty());
        for &id in &dirty_nodes {
            self.bump_plugin_epoch(id);
        }
        let empty = ChangeSet::default();
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        let params = SyncCommitParams {
            changes: &empty,
            viewport: self.viewport,
            viewport_dirty: false,
            layout_ran,
            plugin_dirty_nodes: &dirty_nodes,
            plugin_base_epoch_changed: false,
        };
        self.last_dirty_kind = self.compositor.sync_commit(&env, params, None);
        self.plugin_dirty_scratch = dirty_nodes;
        self.paint_with_store(store);
    }

    /// Returns `true` when `node` is owned by a registered [`EditHandler`].
    #[inline]
    pub fn is_editable_node(&self, store: &NodeStore, node: NodeId) -> bool {
        self.table_registry.edit_handler_for(store, node).is_some()
    }

    /// Returns the viewport visual rectangle of `node` (accounting for ancestor scroll offsets).
    #[inline]
    pub fn visual_rect_of(&self, store: &NodeStore, node: NodeId) -> Option<LayoutRect> {
        self.layout_scene.visual_rect_of(store, node)
    }

    /// Invalidates cached plugin paint state for `node`, updates the compositor chunk, and repaints.
    pub fn invalidate_node_paint(&mut self, store: &NodeStore, node: NodeId) {
        self.bump_plugin_epoch(node);
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        self.compositor.update_dirty_paint_nodes(&env, &[node], None);
        self.paint_with_store(store);
    }

    /// Routes a keyboard press to the focused editable control's [`nativeview_layout::EditHandler`].
    pub fn handle_focused_key(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
        events: &mut EventBatchBuf,
    ) -> Option<EditKeyOutcome> {
        let id = self.focused_node?;
        let mut ctx = EditCtx {
            store,
            text_measurer: self.text_measurer.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let (out, dirty) = self
            .table_registry
            .inner()
            .dispatch_edit_key(&mut ctx, id, key, clipboard)?;
        if dirty {
            self.invalidate_node_paint(store, id);
        }
        Some(out)
    }

    /// Routes a platform IME update to the focused editable control's [`nativeview_layout::EditHandler`].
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
        let mut ctx = EditCtx {
            store,
            text_measurer: self.text_measurer.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let out = self
            .table_registry
            .inner()
            .dispatch_edit_ime(&mut ctx, id, event);
        if out.visual_changed {
            self.invalidate_node_paint(store, id);
        }
        out
    }

    /// Routes bracketed paste text into the focused editable control's [`EditHandler`] without
    /// modifying the clipboard buffer (applying single-line/multiline sanitization and length
    /// bounds).
    pub fn handle_focused_paste(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        text: &str,
        events: &mut EventBatchBuf,
    ) -> EditOutcome {
        let Some(id) = self.focused_node else {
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

    /// Routes a primary pointer press on `next_focus` to its [`EditHandler`] for caret placement,
    /// multi-click selection, and drag-selection initiation.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_focused_pointer_down(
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
        let Some(id) = self.focused_node.filter(|&fid| next_focus == Some(fid)) else {
            self.clear_focused_pointer_drag();
            return false;
        };
        let Some(sys) = self.table_registry.edit_system_for(store, id).cloned() else {
            self.clear_focused_pointer_drag();
            return false;
        };
        let (Some(handler), Some(visual_rect)) =
            (sys.edit_handler(), self.visual_rect_of(store, id))
        else {
            return false;
        };
        let mut ctx = EditCtx {
            store,
            text_measurer: self.text_measurer.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let changed = handler.handle_pointer_down(&mut ctx, id, x, y, visual_rect, click_count);
        if changed {
            self.invalidate_node_paint(store, id);
        }
        changed
    }

    /// Routes pointer motion during drag-selection inside a focused editable control.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_focused_pointer_move(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        events: &mut EventBatchBuf,
    ) -> Option<NodeId> {
        let focused = self.focused_node;
        let visual_rect = focused.and_then(|nid| self.visual_rect_of(store, nid));
        let mut ctx = EditCtx {
            store,
            text_measurer: self.text_measurer.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let changed_id = self
            .table_registry
            .find_edit_handler(|h| h.handle_pointer_move(&mut ctx, focused, x, y, visual_rect));
        if let Some(id) = changed_id {
            self.invalidate_node_paint(store, id);
        }
        changed_id
    }

    /// Annotates resolved pointer events in `batch` with cell-quantized `TARGET_LOCAL_NORM` from
    /// any attached [`super::TuiTableSystem::cell_pointer_norm`] plugin so cell-grid controls
    /// (sliders, steppers, segmented controls) map discrete edge cells to exact endpoints.
    pub fn annotate_cell_pointer_norms(
        &self,
        store: &NodeStore,
        col: u16,
        row: u16,
        batch: &mut EventBatchBuf,
    ) {
        if self.table_registry.is_empty() || batch.is_empty() {
            return;
        }
        for idx in 0..batch.len() {
            let Some(ev) = batch.as_validated().get(idx) else {
                break;
            };
            let Some(kind) = ev.interaction() else {
                continue;
            };
            if !matches!(
                kind,
                InteractionEvent::PointerDown
                    | InteractionEvent::PointerMove
                    | InteractionEvent::PointerUp
            ) {
                continue;
            }
            let owner = pointer_norm_owner(store, ev.node());
            let Some(vrect) = self.visual_rect_of(store, owner) else {
                continue;
            };
            let bounds = self.metrics.snap_rect(vrect);
            let inner = node_content_rect(store, owner, bounds.width, bounds.height, self.metrics);
            let content_bounds = CellRect::new(
                bounds.x.saturating_add(inner.x),
                bounds.y.saturating_add(inner.y),
                inner.width,
                inner.height,
            );
            let rel_col = i32::from(col) - i32::from(content_bounds.x);
            let rel_row = i32::from(row) - i32::from(content_bounds.y);
            if let Some((nx, ny)) = self
                .table_registry
                .cell_pointer_norm(store, owner, rel_col, rel_row, content_bounds)
            {
                batch.set_target_local_norm(idx, nx, ny);
            }
        }
    }

    /// Clears any active pointer drag-selection across registered [`EditHandler`]s.
    #[inline]
    pub fn clear_focused_pointer_drag(&self) {
        self.table_registry
            .for_each_edit_handler(|h| h.clear_pointer_drag());
    }

    /// Returns `true` while any [`EditHandler`] is actively drag-selecting.
    #[inline]
    pub fn is_dragging_selection(&self) -> bool {
        self.table_registry
            .any_edit_handler(|h| h.is_dragging_selection())
    }

    /// Routes an accessibility edit action to the owning [`nativeview_layout::EditHandler`], if any.
    pub fn handle_a11y_edit(
        &mut self,
        store: &NodeStore,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        node: NodeId,
        op: A11yEditOp<'_>,
        events: &mut EventBatchBuf,
    ) -> Option<EditOutcome> {
        let mut ctx = EditCtx {
            store,
            text_measurer: self.text_measurer.as_ref(),
            surface_id,
            timestamp,
            scale_factor: self.viewport.scale_factor,
            events,
        };
        let out = self
            .table_registry
            .inner()
            .dispatch_a11y_edit(&mut ctx, node, op)?;
        if out.visual_changed {
            self.invalidate_node_paint(store, node);
        }
        Some(out)
    }

    /// Scans live laid-out nodes owning `may_be_time_varying` tables and refreshes the backend's
    /// active time-varying node list and state epoch.
    pub fn refresh_time_varying_nodes(&mut self, store: &NodeStore) {
        self.time_varying_nodes.clear();
        self.has_potential_time_varying_nodes = false;
        let tv_mask = self.table_registry.may_be_time_varying_mask();
        if tv_mask == 0 {
            self.time_varying_accum_s = 0.0;
            self.time_varying_state_epoch = 0;
            return;
        }
        self.time_varying_state_epoch = self.table_registry.time_varying_state_epoch();
        let reg = &self.table_registry;
        let layout_scene = &self.layout_scene;
        let out = &mut self.time_varying_nodes;
        let mut has_potential = false;
        reg.for_each_in_mask(tv_mask, |sys| {
            let slot = sys.slot();
            for &nid in store.slot_owners(slot) {
                if store.is_live(nid) && layout_scene.layout_of(nid).is_some() {
                    has_potential = true;
                    if sys.is_time_varying(store, nid) && !out.contains(&nid) {
                        out.push(nid);
                    }
                }
            }
        });
        self.has_potential_time_varying_nodes = has_potential;
        if self.time_varying_nodes.is_empty() {
            self.time_varying_accum_s = 0.0;
        }
    }

    /// Returns `true` while any registered [`nativeview_compositor::CompositorFrameHook`] or
    /// time-varying [`super::TuiTableSystem`] plugin requires subsequent frame ticks.
    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.frame_hooks.needs_next_frame()
            || !self.time_varying_nodes.is_empty()
            || (self.has_potential_time_varying_nodes
                && self.table_registry.time_varying_state_epoch() != self.time_varying_state_epoch)
    }

    /// Advances all registered [`nativeview_compositor::CompositorFrameHook`]s and time-varying
    /// [`super::TuiTableSystem`] plugins by `dt_s` seconds, repaints the cell grid when anything
    /// stepped, and returns whether further ticks are still needed.
    pub fn advance_animations(&mut self, store: &NodeStore, dt_s: f32) -> bool {
        const TIME_VARYING_CADENCE_S: f32 = 0.1;

        let mut tv_stepped = false;
        if self.has_potential_time_varying_nodes
            && self.table_registry.time_varying_state_epoch() != self.time_varying_state_epoch
        {
            self.refresh_time_varying_nodes(store);
            tv_stepped = true;
        }

        if self.frame_hooks.is_empty() && self.time_varying_nodes.is_empty() && !tv_stepped {
            return false;
        }
        let mut hook_stepped = false;
        if !self.frame_hooks.is_empty() {
            let mut composite_dirty = std::mem::take(&mut self.motion_scratch);
            let mut paint_dirty = std::mem::take(&mut self.motion_paint_scratch);
            let mut rect_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
            composite_dirty.clear();
            paint_dirty.clear();
            rect_dirty.clear();

            let (stepped, needs_full) = self.frame_hooks.advance_collecting(
                dt_s,
                &mut composite_dirty,
                &mut paint_dirty,
                &mut rect_dirty,
            );
            if stepped {
                hook_stepped = true;
                let env = SceneSyncEnv {
                    store,
                    layout_scene: &self.layout_scene,
                    focused_node: self.focused_node,
                    frame_hooks: &self.frame_hooks,
                    plugins: &self.table_registry,
                    plugin_epochs: &self.plugin_epochs,
                    base_plugin_epoch: self.base_plugin_epoch,
                };
                if needs_full {
                    let empty = ChangeSet::default();
                    let params = SyncCommitParams {
                        changes: &empty,
                        viewport: self.viewport,
                        viewport_dirty: true,
                        layout_ran: true,
                        plugin_dirty_nodes: &[],
                        plugin_base_epoch_changed: false,
                    };
                    self.last_dirty_kind = self.compositor.sync_commit(&env, params, None);
                } else {
                    if !composite_dirty.is_empty() {
                        self.compositor
                            .update_composite_nodes(&env, &composite_dirty, false);
                    }
                    if !paint_dirty.is_empty() {
                        self.compositor
                            .update_dirty_paint_nodes(&env, &paint_dirty, None);
                    }
                    if !rect_dirty.is_empty() {
                        self.compositor
                            .update_rect_override_nodes(&env, &rect_dirty);
                    }
                }
            }
            self.motion_scratch = composite_dirty;
            self.motion_paint_scratch = paint_dirty;
            self.plugin_dirty_scratch = rect_dirty;
        }

        if !self.time_varying_nodes.is_empty() {
            let prev_len = self.time_varying_nodes.len();
            let reg = &self.table_registry;
            let layout_scene = &self.layout_scene;
            self.time_varying_nodes.retain(|&nid| {
                store.is_live(nid)
                    && layout_scene.layout_of(nid).is_some()
                    && reg.is_node_time_varying(store, nid)
            });
            let expired_any = self.time_varying_nodes.len() < prev_len;
            if dt_s.is_finite() && dt_s > 0.0 {
                self.time_varying_accum_s += dt_s;
            }
            if expired_any || self.time_varying_accum_s >= TIME_VARYING_CADENCE_S {
                if self.time_varying_accum_s >= TIME_VARYING_CADENCE_S {
                    self.time_varying_accum_s %= TIME_VARYING_CADENCE_S;
                }
                tv_stepped = true;
            }
            if self.time_varying_nodes.is_empty() {
                self.time_varying_accum_s = 0.0;
            }
        }

        if hook_stepped || tv_stepped {
            self.paint_with_store(store);
        }

        self.needs_next_frame()
    }
}
