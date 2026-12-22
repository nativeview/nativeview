//! [`StoreBackend`] implementation for [`SvgBackend`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_compositor::{
    next_plugin_epoch, FrameCommitHooks, SceneDirtyKind, SyncCommitParams,
};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use crate::SvgBackend;

impl<L: StoreLayoutEngine> StoreBackend for SvgBackend<L> {
    fn name(&self) -> &'static str {
        "svg"
    }

    fn set_viewport(&mut self, _surface_id: SurfaceId, viewport: Viewport) {
        self.viewport = viewport;
        if self.layout_scene.set_viewport(viewport) {
            self.viewport_dirty = true;
        }
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        let outcome = self.layout_scene.commit_frame_with(
            store,
            changes,
            &mut FrameCommitHooks(&mut self.frame_hooks),
        );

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
        self.buffers.clear();
        self.viewport_dirty = true;
    }
}
