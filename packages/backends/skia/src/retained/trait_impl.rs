//! [`StoreBackend`] implementation and one-shot CPU rasterization helper for [`SkiaBackend`].

use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::{ColorRgba, EventBatchBuf, NodeId, SurfaceId};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use nativeview_compositor::FrameCommitHooks;
use crate::gpu::{self, CpuSkiaSurface, GpuSurfaceBackend};
use crate::retained::{CompositorScene, SceneDirtyKind};
use crate::text::CosmicTextEngine;
use crate::{next_plugin_epoch, PixelBuffer, SkiaBackend};

pub(crate) fn rasterize_onto(
    scene: &CompositorScene,
    text_engine: &Arc<CosmicTextEngine>,
    scale_factor: f32,
    buffer: &mut PixelBuffer,
    clear_color: ColorRgba,
    plugins: Option<gpu::SkiaPluginContext<'_>>,
) {
    let Ok(mut surface) = CpuSkiaSurface::with_text_engine(
        buffer.width(),
        buffer.height(),
        scale_factor,
        Arc::clone(text_engine),
    ) else {
        return;
    };
    if surface
        .render_scene_cached_with_plugins(scene, scale_factor, clear_color, plugins)
        .is_ok()
    {
        let _ = surface.copy_to_pixel_buffer(buffer);
    }
}

impl<L: StoreLayoutEngine> StoreBackend for SkiaBackend<L> {
    fn name(&self) -> &'static str {
        "skia"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.viewport_dirty = true;
        }
        self.layout_tree.set_viewport(surface_id, viewport);
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        let vp_dirty = self.viewport_dirty;
        self.viewport_dirty = false;
        let t_mount = Instant::now();
        let (mut stats, outcome) = self.layout_tree.commit_with(
            store,
            changes,
            &mut FrameCommitHooks(&mut self.frame_hooks),
        );
        let layout_ran = outcome.layout_ran;
        let scroll_changed = self.layout_tree.scene().last_reconciled_scroll_nodes().len();
        let mut scroll_comp = std::mem::take(&mut self.motion_scratch);
        let mut scroll_paint = std::mem::take(&mut self.motion_paint_scratch);
        scroll_comp.clear();
        scroll_paint.clear();
        if (layout_ran || self.frame_hooks.watches_changes(changes)) && !self.frame_hooks.is_empty() {
            self.notify_frame_hooks_after_layout(store, outcome.scroll_only_anchor_update, &mut scroll_comp, &mut scroll_paint);
        }
        if scroll_changed > 0 && !self.frame_hooks.is_empty() {
            for i in 0..scroll_changed {
                let sid = self.layout_tree.scene().last_reconciled_scroll_nodes()[i];
                let (sx, sy) = self.layout_tree.scene().scroll_offset(sid);
                self.frame_hooks.on_scroll(store, sid, sx, sy, &mut scroll_comp, &mut scroll_paint);
            }
        }
        let focus_out = self.apply_focus_recovery(store, outcome.focus);
        let mut plugin_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        plugin_dirty.clear();
        plugin_dirty.extend(focus_out.dirty.into_iter().flatten());
        if !self.table_registry.is_empty() {
            for &id in changes.created.iter().chain(changes.removed.iter()) {
                self.bump_plugin_epoch(id);
                plugin_dirty.push(id);
            }
            for &id in &changes.removed {
                self.table_registry.remove_node(id);
            }
            for tc in changes.tables() {
                if let Some(sys) = self.table_registry.get(tc.slot).cloned() {
                    sys.prepare_batch(store, &tc.nodes, &tc.detached);
                    for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                        self.bump_plugin_epoch(id);
                        plugin_dirty.push(id);
                    }
                    if (self.table_registry.remove_node_mask() & tc.slot.bit()) != 0 {
                        for &id in &tc.detached {
                            sys.remove_node(id);
                        }
                    }
                }
                let watchers = self.table_registry.watchers_of(tc.slot);
                if watchers != 0 {
                    for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                        if store.is_live(id) && (store.node_tables(id).raw() & watchers) != 0 {
                            self.bump_plugin_epoch(id);
                            plugin_dirty.push(id);
                        }
                    }
                }
            }
            let order_len = self.table_registry.len();
            let res_start = plugin_dirty.len();
            store.for_each_slot_owner_referencing_changed_resources(
                &self.table_registry.order_slots()[..order_len],
                changes,
                |_, owner| plugin_dirty.push(owner),
            );
            for &owner in &plugin_dirty[res_start..] {
                self.bump_plugin_epoch(owner);
            }
            let child_inv_mask = self.table_registry.invalidates_on_children_mask();
            if child_inv_mask != 0 && !changes.children.is_empty() {
                for &id in &changes.children {
                    if store.is_live(id) && (store.node_tables(id).raw() & child_inv_mask) != 0 {
                        self.bump_plugin_epoch(id);
                        plugin_dirty.push(id);
                    }
                }
            }
        }
        let base_dirty = std::mem::replace(&mut self.plugin_base_epoch_dirty, false);
        if base_dirty {
            self.sync_table_hit_test_hooks();
        }
        let chunks_before = self.scene.stats().chunks_emitted;
        let dirty_kind = self.sync_scene_for_commit(
            store,
            changes,
            vp_dirty,
            layout_ran,
            &plugin_dirty,
            base_dirty,
        );
        if !self.frame_hooks.is_empty() {
            if !scroll_comp.is_empty() { self.update_scene_composite_nodes(store, &scroll_comp); }
            if !scroll_paint.is_empty() { self.update_scene_paint_nodes(store, &scroll_paint); }
            scroll_comp.clear();
            self.frame_hooks.take_rect_dirty(&mut scroll_comp);
            if !scroll_comp.is_empty() { self.update_scene_rect_override_nodes(store, &scroll_comp); }
            // Always consume the request; a layout/tree commit already synced the full scene.
            if self.frame_hooks.take_needs_full_sync() && dirty_kind != SceneDirtyKind::LayoutOrTree {
                self.sync_full_scene(store);
            }
        }
        self.motion_scratch = scroll_comp;
        self.motion_paint_scratch = scroll_paint;
        let chunks_delta = self
            .scene
            .stats()
            .chunks_emitted
            .saturating_sub(chunks_before);
        self.last_commit_dirty_kind = dirty_kind;
        self.last_commit_chunks_delta = chunks_delta as u32;
        self.plugin_dirty_scratch = plugin_dirty;
        stats.mount_us = nativeview_abi::DurationUs(t_mount.elapsed().as_micros() as u64);
        stats.mutation_count = match dirty_kind {
            SceneDirtyKind::None => 0,
            SceneDirtyKind::CompositeOnly => (changes.touched.len().max(scroll_changed)) as u32,
            SceneDirtyKind::PaintOnly | SceneDirtyKind::LayoutOrTree => {
                chunks_delta.max(changes.removed.len() as u64) as u32
            }
        };
        Ok(stats)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        self.layout_tree.drain_events(out);
        if !self.table_events.is_empty() {
            out.extend_from_validated(self.table_events.as_validated());
            self.table_events.clear();
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_tree.layout_of(node_id)
    }

    fn reset(&mut self) {
        self.layout_tree.reset();
        self.display_list.ops.clear();
        self.scene.clear();
        self.viewport_dirty = true;
        self.focused_node = None;
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.table_events.clear();
        self.plugin_epochs.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
    }
}
