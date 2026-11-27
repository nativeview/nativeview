//! `SkiaBackend` integration helpers bridging `NodeStore`/`HeadlessBackend`/`MotionDriver` into
//! [`super::CompositorScene`].

use nve_abi::NodeId;
use nve_engine::StoreLayoutEngine;
use nve_store::{ChangeSet, NodeId as StoreNodeId, NodeStore};

use super::emit::SceneSyncEnv;
use super::{CompositorScene, SceneDirtyKind};
use crate::table_system::SkiaTableRegistry;
use crate::{DisplayList, SkiaBackend};

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the retained local-space [`CompositorScene`].
    #[inline]
    pub fn scene(&self) -> &CompositorScene {
        &self.scene
    }

    /// Returns `true` when `scene()` is the active representation (live `NodeStore` commits), or
    /// `false` during Frame-0 `SceneRelocView` cold start before the first live commit.
    #[inline]
    pub fn is_scene_active(&self) -> bool {
        self.scene_active && self.scene.is_initialized()
    }

    /// Disjoint borrows of `(scene, table_registry, table_events)` for GPU/Skia/software rendering.
    #[inline]
    pub fn scene_paint_parts_mut(
        &mut self,
    ) -> (&CompositorScene, &SkiaTableRegistry, &mut nve_store::TableEventBus) {
        (&self.scene, &self.table_registry, &mut self.table_events)
    }

    /// Materializes the active retained [`CompositorScene`] into [`Self::display_list`] on demand.
    pub fn materialize_display_list(&mut self) -> &DisplayList {
        if self.scene_active && self.scene.is_initialized() {
            self.scene
                .materialize_display_list(self.viewport.scale_factor, &mut self.display_list);
        }
        &self.display_list
    }

    pub(crate) fn sync_scene_for_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        viewport_dirty: bool,
        plugin_dirty_nodes: &[StoreNodeId],
        plugin_base_epoch_changed: bool,
    ) -> SceneDirtyKind {
        let env = SceneSyncEnv {
            store,
            layout_tree: &self.layout_tree,
            scroll_offsets: &self.scroll_offsets,
            focus: &self.focus,
            motion: &self.motion,
            table_registry: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            text_engine: self.text_engine.as_ref(),
        };
        let kind = self.scene.sync_commit(
            &env,
            changes,
            self.viewport,
            viewport_dirty,
            plugin_dirty_nodes,
            plugin_base_epoch_changed,
        );
        self.scene_active = true;
        kind
    }

    pub(crate) fn update_scene_scroll(
        &mut self,
        store: &NodeStore,
        scroll_id: StoreNodeId,
        clamped_x: f32,
        clamped_y: f32,
    ) {
        let env = SceneSyncEnv {
            store,
            layout_tree: &self.layout_tree,
            scroll_offsets: &self.scroll_offsets,
            focus: &self.focus,
            motion: &self.motion,
            table_registry: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            text_engine: self.text_engine.as_ref(),
        };
        let _ = self.scene.update_scroll(&env, scroll_id, clamped_x, clamped_y);
    }

    pub(crate) fn update_scene_composite_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        let env = SceneSyncEnv {
            store,
            layout_tree: &self.layout_tree,
            scroll_offsets: &self.scroll_offsets,
            focus: &self.focus,
            motion: &self.motion,
            table_registry: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            text_engine: self.text_engine.as_ref(),
        };
        self.scene.update_composite_nodes(&env, nodes);
    }

    pub(crate) fn update_scene_paint_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        let env = SceneSyncEnv {
            store,
            layout_tree: &self.layout_tree,
            scroll_offsets: &self.scroll_offsets,
            focus: &self.focus,
            motion: &self.motion,
            table_registry: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            text_engine: self.text_engine.as_ref(),
        };
        self.scene.update_dirty_paint_nodes(&env, nodes);
    }

    pub(crate) fn sync_full_scene(&mut self, store: &NodeStore) {
        let empty = ChangeSet::default();
        self.sync_scene_for_commit(store, &empty, true, &[], true);
    }

    pub(crate) fn bump_plugin_nodes_referencing_changed_resources(
        &mut self,
        store: &NodeStore,
        slot: nve_store::TableSlot,
        changes: &ChangeSet,
        dirty_out: &mut Vec<StoreNodeId>,
    ) {
        let Some((rows, owners, row_count)) = store.table_storage(slot) else {
            return;
        };
        let total_changed = changes.resources_defined.len() + changes.resources_released.len();
        if total_changed == 0 || row_count == 0 {
            return;
        }
        // Build an O(1) hash set when many resources changed in one commit; keep tiny commits
        // zero-allocation via direct linear lookup.
        let changed_set = (total_changed > 4).then(|| {
            let mut set = std::collections::HashSet::with_capacity_and_hasher(
                total_changed,
                crate::slab_lru::FastBuildHasher,
            );
            set.extend(changes.resources_defined.iter().copied());
            set.extend(changes.resources_released.iter().copied());
            set
        });
        let is_changed = |rid: nve_store::ResourceId| -> bool {
            if let Some(ref set) = changed_set {
                set.contains(&rid)
            } else {
                changes.resources_defined.contains(&rid)
                    || changes.resources_released.contains(&rid)
            }
        };

        let Some(desc) = store.table_desc(slot) else {
            let words_per_row = rows.len() / row_count;
            if words_per_row == 0 {
                return;
            }
            for r in 0..row_count {
                let raw_owner = owners.get(r).copied().unwrap_or(0);
                if raw_owner == 0 {
                    continue;
                }
                let row_base = r * words_per_row;
                let row_slice = &rows[row_base..row_base + words_per_row];
                let references_changed = row_slice.iter().any(|&word| {
                    let rid = nve_store::ResourceId(word);
                    !rid.is_none() && is_changed(rid)
                });
                if references_changed {
                    let owner = StoreNodeId(raw_owner);
                    self.bump_plugin_epoch(owner);
                    dirty_out.push(owner);
                }
            }
            return;
        };
        let res_mask = desc.resource_words;
        let words_per_row = desc.words();
        if res_mask == 0 || words_per_row == 0 {
            return;
        }
        for r in 0..row_count {
            let raw_owner = owners.get(r).copied().unwrap_or(0);
            if raw_owner == 0 {
                continue;
            }
            let row_base = r * words_per_row;
            let mut m = res_mask;
            while m != 0 {
                let w = m.trailing_zeros() as usize;
                m &= m - 1;
                if let Some(&word) = rows.get(row_base + w) {
                    let rid = nve_store::ResourceId(word);
                    if !rid.is_none() && is_changed(rid) {
                        let owner = StoreNodeId(raw_owner);
                        self.bump_plugin_epoch(owner);
                        dirty_out.push(owner);
                        break;
                    }
                }
            }
        }
    }
}
