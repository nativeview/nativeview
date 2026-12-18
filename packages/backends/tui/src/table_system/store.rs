//! [`StoreBackend`] implementation for [`TuiBackend`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_compositor::{
    next_plugin_epoch, FrameCommitHooks, SceneDirtyKind, SyncCommitParams,
};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use crate::TuiBackend;

impl<L: StoreLayoutEngine> StoreBackend for TuiBackend<L> {
    fn name(&self) -> &'static str {
        "tui"
    }

    fn set_viewport(&mut self, _surface_id: SurfaceId, viewport: Viewport) {
        let raw_cols = (viewport.width / self.metrics.cell_width)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16;
        let raw_rows = (viewport.height / self.metrics.cell_height)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16;
        let (cols, rows) = crate::terminal::tty::clamp_terminal_dims(raw_cols, raw_rows);
        self.term_rows = rows;
        self.flusher.on_terminal_resize(cols, rows);
        let target_rows = if self.flusher.screen_mode().is_inline() {
            self.rows.min(self.inline_max_rows()).max(1)
        } else {
            rows
        };
        if self.cols != cols || self.rows != target_rows {
            self.cols = cols;
            self.rows = target_rows;
            self.buffer.resize(cols, target_rows);
            self.curr_painted = false;
        }
        let eff_vp = if self.flusher.screen_mode().is_inline() {
            self.metrics.viewport_for_cells(cols, target_rows)
        } else {
            viewport
        };
        self.viewport = eff_vp;
        if self.layout_scene.set_viewport(eff_vp) {
            self.viewport_dirty = true;
            self.curr_painted = false;
        }
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        if self.flusher.screen_mode().is_inline() {
            self.measure_and_resize_inline(store);
        }
        let prev_focused = self.focused_node;
        let outcome = self.layout_scene.commit_frame_with(
            store,
            changes,
            &mut FrameCommitHooks(&mut self.frame_hooks),
        );
        self.focused_node = self.layout_scene.interaction_tracker().focused();
        self.notify_focus_transition(store, prev_focused);
        if let Some(fid) = self.focused_node {
            self.table_registry
                .for_each_edit_handler(|h| h.on_commit_sync(store, fid));
        }

        let mut plugin_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        plugin_dirty.clear();
        if !self.table_registry.is_empty() {
            for &removed in &changes.removed {
                self.table_registry.remove_node(removed);
            }
            for tc in changes.tables() {
                let slot = tc.slot;
                if let Some(sys) = self.table_registry.get(slot) {
                    sys.prepare_batch(store, &tc.nodes, &tc.detached);
                    for &nid in tc.nodes.iter().chain(tc.detached.iter()) {
                        self.bump_plugin_epoch(nid);
                        plugin_dirty.push(nid);
                    }
                }
                let watchers = self.table_registry.watchers_of(slot);
                if watchers != 0 {
                    for &nid in tc.nodes.iter().chain(tc.detached.iter()) {
                        if store.is_live(nid) && (store.node_tables(nid).raw() & watchers) != 0 {
                            self.bump_plugin_epoch(nid);
                            plugin_dirty.push(nid);
                        }
                    }
                }
            }
            let child_mask = self.table_registry.invalidates_on_children_mask();
            if child_mask != 0 {
                for &nid in &changes.children {
                    if store.is_live(nid) && (store.node_tables(nid).raw() & child_mask) != 0 {
                        self.bump_plugin_epoch(nid);
                        plugin_dirty.push(nid);
                    }
                }
            }
        }
        let base_changed = self.plugin_base_epoch_dirty;
        self.plugin_base_epoch_dirty = false;
        self.refresh_time_varying_nodes(store);

        let params = SyncCommitParams {
            changes,
            viewport: self.viewport,
            viewport_dirty: self.viewport_dirty,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &plugin_dirty,
            plugin_base_epoch_changed: base_changed,
        };
        let dirty = self.with_compositor(store, |compositor, env| {
            compositor.sync_commit(env, params, None)
        });
        self.plugin_dirty_scratch = plugin_dirty;
        self.viewport_dirty = false;
        self.last_dirty_kind = dirty;

        if dirty != SceneDirtyKind::None || self.buffer.force_full() {
            if self.auto_paint {
                self.paint_with_store(store);
            } else {
                self.curr_painted = false;
            }
        }

        let mutation_count = if dirty != SceneDirtyKind::None { 1 } else { 0 };
        Ok(BackendApplyStats {
            mutation_count,
            ..BackendApplyStats::default()
        })
    }

    fn drain_events(&mut self, _out: &mut EventBatchBuf) {}

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_scene.layout_of(node_id)
    }

    fn reset(&mut self) {
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.plugin_epochs.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
        self.compositor.clear();
        self.layout_scene.reset();
        self.layout_scene.set_viewport(self.viewport);
        self.buffer.curr_mut().clear();
        self.buffer.mark_full_redraw();
        self.presenter.reset();
        self.focused_node = None;
        self.last_caret = None;
        self.last_caret_color = None;
        self.time_varying_nodes.clear();
        self.time_varying_accum_s = 0.0;
        self.has_potential_time_varying_nodes = false;
        self.time_varying_state_epoch = 0;
        self.flusher.reset_cursor_state();
        self.flusher.reset_inline_state();
        self.viewport_dirty = true;
        self.curr_painted = false;
    }
}
