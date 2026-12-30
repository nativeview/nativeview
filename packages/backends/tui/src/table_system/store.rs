//! [`StoreBackend`] implementation for [`TuiBackend`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_compositor::{
    next_plugin_epoch, replay_scene_into, FrameCommitHooks, SceneDirtyKind, SyncCommitParams,
};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use crate::{CellReplaySink, CursorShape, HardwareCursor, TuiBackend};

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
        self.table_registry.prepare_commit(
            store,
            changes,
            &mut self.plugin_epochs,
            &mut plugin_dirty,
            false,
        );
        let mut param_dirty = std::mem::take(&mut self.table_registry.param_dirty_scratch);
        param_dirty.clear();
        if !self.frame_hooks.is_empty() {
            self.frame_hooks.take_param_dirty(&mut param_dirty);
            if !param_dirty.is_empty()
                || self.frame_hooks.has_param_overrides()
                || !self.table_registry.param_overrides_is_empty()
            {
                self.frame_hooks
                    .collect_all_param_overrides(self.table_registry.param_overrides_mut());
            }
            for &id in &param_dirty {
                self.bump_plugin_epoch(id);
                if !plugin_dirty.contains(&id) {
                    plugin_dirty.push(id);
                }
            }
        } else if !self.table_registry.param_overrides_is_empty() {
            self.table_registry.clear_param_overrides();
        }
        self.table_registry.param_dirty_scratch = param_dirty;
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
        self.table_registry.clear_param_overrides();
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

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Computes the desired [`HardwareCursor`] for the current frame from the last painted text
    /// caret (`FillSnappedRect`), returning `None` when no caret is active so non-text focus rings
    /// stay unobstructed.
    pub fn hardware_cursor(&self) -> Option<HardwareCursor> {
        let (col, row) = self.last_caret?;
        Some(HardwareCursor {
            col: col.min(self.cols.saturating_sub(1)),
            row: row.min(self.rows.saturating_sub(1)),
            visible: true,
            shape: CursorShape::Bar,
            blink: false,
            color: self.last_caret_color,
        })
    }

    /// Replays the retained [`CompositorScene`](nativeview_compositor::CompositorScene) into
    /// `buffer.curr` without plugin dispatch.
    pub fn paint(&mut self) {
        self.buffer.curr_mut().clear();
        let mut sink = CellReplaySink::new(self.buffer.curr_mut(), self.metrics, self.mode_2027);
        replay_scene_into(&self.compositor, &mut sink);
        self.last_caret = sink.last_caret();
        self.last_caret_color = sink.last_caret_color();
        self.curr_painted = true;
    }

    /// Replays the retained [`CompositorScene`](nativeview_compositor::CompositorScene) into
    /// `buffer.curr` with [`TuiTableSystem`](crate::TuiTableSystem) plugin dispatch over `store`
    /// (zero heap allocations once warm).
    pub fn paint_with_store(&mut self, store: &NodeStore) {
        self.buffer.curr_mut().clear();
        self.presenter.begin_frame();
        let mut sink = CellReplaySink::with_plugins_and_presenter(
            self.buffer.curr_mut(),
            self.metrics,
            self.mode_2027,
            store,
            &self.table_registry,
            self.focused_node,
            self.layout_scene.interaction_tracker(),
            Some(&mut self.presenter),
        );
        replay_scene_into(&self.compositor, &mut sink);
        self.last_caret = sink.last_caret();
        self.last_caret_color = sink.last_caret_color();
        self.curr_painted = true;
    }

    /// Paints into `buffer.curr` via [`Self::paint_with_store`] only when `buffer.curr` has not
    /// already been painted since the last [`Self::flush`], avoiding double painting per frame.
    #[inline]
    pub fn ensure_painted_with_store(&mut self, store: &NodeStore) {
        if !self.curr_painted {
            self.paint_with_store(store);
        }
    }

    /// Flushes the cell diff and optional hardware cursor into `out`, then swaps and clears the
    /// double buffer in place (zero heap allocations once warm).
    pub fn flush(&mut self, cursor: Option<HardwareCursor>, out: &mut Vec<u8>) -> usize {
        let dirty = self
            .flusher
            .flush_with_rasters(&mut self.buffer, cursor, Some(&mut self.presenter), out);
        self.buffer.finish_frame();
        self.curr_painted = false;
        dirty
    }

    /// Flushes the cell diff into `out` while retaining `self.grid()` readable for inspection.
    pub fn flush_retaining_grid(
        &mut self,
        cursor: Option<HardwareCursor>,
        out: &mut Vec<u8>,
    ) -> usize {
        let dirty = self
            .flusher
            .flush_with_rasters(&mut self.buffer, cursor, Some(&mut self.presenter), out);
        self.buffer.commit_present();
        dirty
    }

    /// Renders the currently painted cell grid as plain UTF-8 text (for `--screenshot` and text
    /// goldens).
    pub fn snapshot_text(&self) -> String {
        self.buffer.curr().to_plain_text()
    }

    /// Renders the currently painted cell grid as a self-contained truecolor SVG snapshot.
    pub fn snapshot_svg(&self) -> String {
        self.buffer.curr().to_svg(self.media_env().dark_mode)
    }

    /// Hit-tests terminal cell `(col, row)` at its logical-point center.
    pub fn hit_test_cell(&self, store: &NodeStore, col: u16, row: u16) -> Option<NodeId> {
        let (x, y) = self.metrics.cell_center_points(col, row);
        self.layout_scene.hit_test(store, x, y)
    }

    /// Scrolls `scroll_id` by `(dx, dy)` logical points, moves what is anchored in it with it,
    /// syncs the compositor scroll offset, and repaints the cell grid when the offset moved.
    pub fn scroll_by(&mut self, store: &NodeStore, scroll_id: NodeId, dx: f32, dy: f32) -> bool {
        let (clamped_x, clamped_y, changed) =
            self.layout_scene.apply_scroll_delta(store, scroll_id, dx, dy);
        if !changed {
            return false;
        }
        let hooks = &self.frame_hooks;
        self.layout_scene.clear_changed_rects();
        let is_laid_out =
            self.layout_scene.follow_anchors(store, |id, base| hooks.resolve_transform(id, base));
        let has_moved = is_laid_out || self.layout_scene.layout_engine().has_in_tree_anchors();
        self.with_compositor(store, |compositor, env| {
            if has_moved {
                compositor.sync_layout_delta(env, &[], None);
            }
            let _ = compositor.update_scroll(env, scroll_id, clamped_x, clamped_y);
        });
        if self.auto_paint {
            self.paint_with_store(store);
        } else {
            self.curr_painted = false;
        }
        true
    }
}
