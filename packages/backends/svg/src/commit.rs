//! [`StoreBackend`] implementation for [`SvgBackend`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_compositor::{
    next_plugin_epoch, FrameCommitHooks, SceneDirtyKind, SceneSyncEnv, SyncCommitParams,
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
        let viewport = Viewport {
            width: crate::paint::writer::viewport_edge(viewport.width),
            height: crate::paint::writer::viewport_edge(viewport.height),
            scale_factor: nativeview_compositor::sanitize_scale(nativeview_layout::sanitize_scale_factor(viewport.scale_factor)),
        };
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
        self.table_registry.prepare_commit(
            store,
            changes,
            &mut self.plugin_epochs,
            &mut plugin_dirty,
            false,
        );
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
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: None,
            frame_hooks: &self.frame_hooks,
            plugins: &*self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        let dirty = self.compositor.sync_commit(&env, params, None);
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
