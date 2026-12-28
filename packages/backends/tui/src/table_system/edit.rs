//! Generic focused-control [`EditHandler`] dispatch and [`CompositorFrameHook`] animation stepping
//! on [`TuiBackend`].

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FocusMove, InteractionEvent, NodeId};
use nativeview_compositor::{EditHostBackend, RetainedTableRegistry, SyncCommitParams};
use nativeview_engine::ext::input::pointer_norm_owner;
use nativeview_engine::LayoutRect;
use nativeview_layout::{FocusTraverseFlags, StoreLayoutEngine, TextMeasurer};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::FocusModality;

use crate::table_system::{node_content_rect, TuiTableSystem};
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
            self.with_compositor(store, |compositor, env| {
                for &sid in env.layout_scene.last_focus_scroll_dirty() {
                    let (sx, sy) = env.layout_scene.scroll_offset(sid);
                    let _ = compositor.update_scroll(env, sid, sx, sy);
                }
            });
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
        let params = SyncCommitParams {
            changes: &empty,
            viewport: self.viewport,
            viewport_dirty: false,
            layout_ran,
            plugin_dirty_nodes: &dirty_nodes,
            plugin_base_epoch_changed: false,
        };
        let dirty = self.with_compositor(store, |compositor, env| {
            compositor.sync_commit(env, params, None)
        });
        self.last_dirty_kind = dirty;
        self.plugin_dirty_scratch = dirty_nodes;
        if self.auto_paint {
            self.paint_with_store(store);
        } else {
            self.curr_painted = false;
        }
    }

    /// Returns the viewport visual rectangle of `node` (accounting for ancestor scroll offsets).
    #[inline]
    pub fn visual_rect_of(&self, store: &NodeStore, node: NodeId) -> Option<LayoutRect> {
        self.layout_scene.visual_rect_of(store, node)
    }

    /// Invalidates cached plugin paint state for `node`, updates the compositor chunk, and repaints.
    pub fn invalidate_node_paint(&mut self, store: &NodeStore, node: NodeId) {
        self.bump_plugin_epoch(node);
        self.with_compositor(store, |compositor, env| {
            compositor.update_dirty_paint_nodes(env, &[node], None);
        });
        if self.auto_paint {
            self.paint_with_store(store);
        } else {
            self.curr_painted = false;
        }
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
            let mut param_dirty = std::mem::take(&mut self.table_registry.param_dirty_scratch);
            composite_dirty.clear();
            paint_dirty.clear();
            rect_dirty.clear();
            param_dirty.clear();

            let (stepped, needs_full) = self.frame_hooks.advance_collecting(
                dt_s,
                &mut composite_dirty,
                &mut paint_dirty,
                &mut rect_dirty,
                &mut param_dirty,
            );
            if !param_dirty.is_empty() || (stepped && needs_full) {
                self.frame_hooks
                    .collect_all_param_overrides(self.table_registry.param_overrides_mut());
            }
            if stepped {
                hook_stepped = true;
                for &id in &param_dirty {
                    self.bump_plugin_epoch(id);
                }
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
                    self.last_dirty_kind = self.with_compositor(store, |compositor, env| {
                        compositor.sync_commit(env, params, None)
                    });
                } else {
                    self.with_compositor(store, |compositor, env| {
                        if !composite_dirty.is_empty() {
                            compositor.update_composite_nodes(env, &composite_dirty, false);
                        }
                        if !paint_dirty.is_empty() {
                            compositor.update_dirty_paint_nodes(env, &paint_dirty, None);
                        }
                        if !rect_dirty.is_empty() {
                            compositor.update_rect_override_nodes(env, &rect_dirty);
                        }
                        if !param_dirty.is_empty() {
                            compositor.update_plugin_epoch_nodes(env, &param_dirty);
                        }
                    });
                }
            }
            self.motion_scratch = composite_dirty;
            self.motion_paint_scratch = paint_dirty;
            self.plugin_dirty_scratch = rect_dirty;
            self.table_registry.param_dirty_scratch = param_dirty;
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
            if self.auto_paint {
                self.paint_with_store(store);
            } else {
                self.curr_painted = false;
            }
        }

        self.needs_next_frame()
    }
}

impl<L: StoreLayoutEngine> EditHostBackend for TuiBackend<L> {
    type System = Arc<dyn TuiTableSystem>;

    #[inline]
    fn edit_focused_node(&self) -> Option<NodeId> {
        self.focused_node
    }

    #[inline]
    fn edit_table_registry(&self) -> &RetainedTableRegistry<Self::System> {
        &self.table_registry
    }

    #[inline]
    fn edit_text_measurer(&self) -> &dyn TextMeasurer {
        self.text_measurer.as_ref()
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
}
