//! `SkiaBackend` integration helpers bridging `NodeStore`/`HeadlessBackend`/`CompositorFrameHookList` into
//! [`super::CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use nativeview_compositor::{SceneSyncEnv, SyncCommitParams};

use super::{CompositorScene, SceneDirtyKind};
use crate::table_system::SkiaTableRegistry;
use crate::{DisplayList, SkiaBackend};

macro_rules! sync_env {
    ($self:expr, $store:expr) => {
        SceneSyncEnv {
            store: $store,
            layout_scene: $self.layout_tree.scene(),
            focused_node: $self.focused_node,
            frame_hooks: &$self.frame_hooks,
            plugins: &$self.table_registry,
            plugin_epochs: &$self.plugin_epochs,
            base_plugin_epoch: $self.base_plugin_epoch,
        }
    };
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the retained local-space [`CompositorScene`].
    #[inline]
    pub fn scene(&self) -> &CompositorScene {
        &self.scene
    }

    /// Borrows `(scene, table_registry)` for rendering the scene with its plugins.
    #[inline]
    pub fn scene_paint_parts(&self) -> (&CompositorScene, &SkiaTableRegistry) {
        (&self.scene, &self.table_registry)
    }

    /// Materializes the retained [`CompositorScene`] into [`DisplayList`] on demand (for
    /// diagnostics, prerender inspection, and tests).
    pub fn materialize_display_list(&mut self) -> &DisplayList {
        self.scene
            .materialize_display_list(self.viewport.scale_factor, &mut self.display_list);
        &self.display_list
    }

    pub(crate) fn sync_scene_for_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        viewport_dirty: bool,
        layout_ran: bool,
        plugin_dirty_nodes: &[NodeId],
        plugin_base_epoch_changed: bool,
    ) -> SceneDirtyKind {
        let env = sync_env!(self, store);
        self.scene.sync_commit(
            &env,
            SyncCommitParams {
                changes,
                viewport: self.viewport,
                viewport_dirty,
                layout_ran,
                plugin_dirty_nodes,
                plugin_base_epoch_changed,
            },
            None,
        )
    }

    pub(crate) fn update_scene_scroll(&mut self, store: &NodeStore, scroll_id: NodeId, clamped_x: f32, clamped_y: f32) {
        if !self.scene.is_initialized() { return; }
        if !self.frame_hooks.is_empty() {
            let mut comp = std::mem::take(&mut self.motion_scratch);
            let mut paint = std::mem::take(&mut self.motion_paint_scratch);
            comp.clear();
            paint.clear();
            self.frame_hooks.on_scroll(store, scroll_id, clamped_x, clamped_y, &mut comp, &mut paint);
            if !comp.is_empty() { self.update_scene_composite_nodes(store, &comp); }
            if !paint.is_empty() { self.update_scene_paint_nodes(store, &paint); }
            self.motion_scratch = comp;
            self.motion_paint_scratch = paint;
        }
        let env = sync_env!(self, store);
        let _ = self.scene.update_scroll(&env, scroll_id, clamped_x, clamped_y);
        if !self.frame_hooks.is_empty() && self.frame_hooks.take_needs_full_sync() {
            self.sync_full_scene(store);
        }
    }

    pub(crate) fn update_scene_composite_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            return;
        }
        let mut refresh_overlays = false;
        if self.layout_tree.scene().any_overlay_anchor_affected(store, nodes) {
            let any_tf_changed = nodes.iter().any(|&id| {
                let eff_tf = self
                    .frame_hooks
                    .resolve_transform(id, self.layout_tree.effective_transform(store, id))
                    .filter(|t| !t.is_identity());
                match self.scene.transform_for_node(id) {
                    Some(prev) => {
                        let prev_tf = prev.has_transform().then_some(prev.local_transform);
                        prev_tf != eff_tf
                    }
                    None => eff_tf.is_some(),
                }
            });
            if any_tf_changed {
                let frame_hooks = &self.frame_hooks;
                self.layout_tree
                    .scene_mut()
                    .reconcile_overlays_with_transform(store, |id, base| {
                        frame_hooks.resolve_transform(id, base)
                    });
                refresh_overlays = true;
            }
        }
        let env = sync_env!(self, store);
        self.scene.update_composite_nodes(&env, nodes, refresh_overlays);
    }

    pub(crate) fn update_scene_paint_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            return;
        }
        let env = sync_env!(self, store);
        self.scene.update_dirty_paint_nodes(&env, nodes, None);
    }

    pub(crate) fn update_scene_rect_override_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() || nodes.is_empty() {
            return;
        }
        let env = sync_env!(self, store);
        self.scene.update_rect_override_nodes(&env, nodes);
    }

    pub(crate) fn reconcile_overlays_if_open(&mut self, store: &NodeStore) {
        if self.layout_tree.scene().layout_engine().has_in_tree_anchors() {
            let frame_hooks = &self.frame_hooks;
            self.layout_tree
                .scene_mut()
                .reconcile_in_tree_anchors_with_transform(store, |id, base| {
                    frame_hooks.resolve_transform(id, base)
                });
            let (mut moved, mut paint) = (std::mem::take(&mut self.motion_scratch), std::mem::take(&mut self.motion_paint_scratch));
            moved.clear();
            paint.clear();
            if !self.frame_hooks.is_empty() {
                self.notify_frame_hooks_after_layout(store, true, &mut moved, &mut paint);
                moved.clear();
            }
            if let Some(cr) = self.layout_tree.scene().changed_rects() { moved.extend_from_slice(cr); }
            self.frame_hooks.take_rect_dirty(&mut moved);
            if !moved.is_empty() { self.update_scene_rect_override_nodes(store, &moved); }
            (self.motion_scratch, self.motion_paint_scratch) = (moved, paint);
        }
        if !self.layout_tree.scene().open_overlays().is_empty() {
            let frame_hooks = &self.frame_hooks;
            self.layout_tree
                .scene_mut()
                .reconcile_overlays_with_transform(store, |id, base| {
                    frame_hooks.resolve_transform(id, base)
                });
        }
    }

    pub(crate) fn sync_layout_delta(&mut self, store: &NodeStore, dirty_nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            self.sync_full_scene(store);
            return;
        }
        if !self.frame_hooks.is_empty() {
            self.reconcile_overlays_if_open(store);
        }
        let env = sync_env!(self, store);
        self.scene.sync_layout_delta(&env, dirty_nodes, None);
    }

    pub(crate) fn sync_full_scene(&mut self, store: &NodeStore) {
        let empty = ChangeSet::default();
        self.sync_scene_for_commit(store, &empty, true, true, &[], true);
    }
}
