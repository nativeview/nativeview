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

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Renders `origin_rect` of the retained [`CompositorScene`] (including plugins) through
    /// `filter` (subtree isolation and/or node exclusion masks) onto a single CPU raster surface
    /// and reads back straight-alpha `RGBA8888` bytes directly into an owned `Vec<u8>`.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize_filtered_rgba_with_store(
        &self,
        store: &NodeStore,
        filter: nativeview_compositor::ReplayFilter<'_>,
        origin_rect: LayoutRect,
        width: u32,
        height: u32,
        scale_factor: f32,
        clear_color: ColorRgba,
    ) -> Result<Vec<u8>, crate::GpuSurfaceError> {
        let byte_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| {
                crate::GpuSurfaceError::SurfaceCreationFailed(format!(
                    "filtered raster dimensions overflow: {width}x{height}"
                ))
            })?;
        let w_i32 = i32::try_from(width).map_err(|_| {
            crate::GpuSurfaceError::SurfaceCreationFailed(format!("width exceeds i32: {width}"))
        })?;
        let h_i32 = i32::try_from(height).map_err(|_| {
            crate::GpuSurfaceError::SurfaceCreationFailed(format!("height exceeds i32: {height}"))
        })?;
        let mut sk_surface = skia_safe::surfaces::raster_n32_premul((w_i32, h_i32)).ok_or_else(
            || {
                crate::GpuSurfaceError::SurfaceCreationFailed(format!(
                    "raster_n32_premul returned None for {width}x{height}"
                ))
            },
        )?;
        let renderer = crate::SkiaCanvasRenderer::with_text_engine(Arc::clone(&self.text_engine));
        sk_surface.canvas().clear(crate::to_skia_color(clear_color));
        {
            let mut caches = renderer.caches.borrow_mut();
            crate::retained::replay::skia::paint_scene_onto_skia_target_filtered(
                &self.scene,
                sk_surface.canvas(),
                renderer.font_mgr(),
                &self.text_engine,
                &mut caches,
                scale_factor,
                origin_rect,
                filter,
                Some((store, &self.table_registry)),
            );
        }
        let info = skia_safe::ImageInfo::new(
            (w_i32, h_i32),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        let row_bytes = (width as usize) * 4;
        let mut out = vec![0u8; byte_len];
        if !sk_surface.read_pixels(&info, &mut out, row_bytes, (0, 0)) {
            return Err(crate::GpuSurfaceError::ReadbackFailed(format!(
                "skia_safe::Surface::read_pixels failed for {width}x{height}"
            )));
        }
        Ok(out)
    }
}

impl<L: StoreLayoutEngine> StoreBackend for SkiaBackend<L> {
    fn name(&self) -> &'static str {
        "skia"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.surface_id = surface_id;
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
        let (mut stats, outcome) = self.layout_tree.commit_scene_with(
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
                let scene = self.layout_tree.scene();
                let sid = scene.last_reconciled_scroll_nodes()[i];
                let (sx, sy) = scene.scroll_offset(sid);
                let offsets_of = |id: NodeId| nativeview_compositor::scene_layout_offsets(scene, store, id);
                self.frame_hooks.on_scroll_with_offsets(store, sid, sx, sy, &offsets_of, &mut scroll_comp, &mut scroll_paint);
            }
        }
        let focus_out = self.apply_focus_recovery(store, outcome.focus);
        let mut plugin_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        plugin_dirty.clear();
        plugin_dirty.extend(focus_out.dirty.into_iter().flatten());
        self.sync_edit_repaint(store, &mut plugin_dirty);
        self.table_registry.prepare_commit(store, changes, &mut self.plugin_epochs, &mut plugin_dirty);
        let base_dirty = std::mem::replace(&mut self.plugin_base_epoch_dirty, false);
        if base_dirty {
            self.sync_table_hit_test_hooks();
        }
        let mut param_dirty = std::mem::take(&mut self.param_dirty_scratch);
        param_dirty.clear();
        if !self.frame_hooks.is_empty() {
            self.frame_hooks.take_param_dirty(&mut param_dirty);
            self.refresh_param_overrides(!param_dirty.is_empty());
            for &id in &param_dirty {
                self.bump_plugin_epoch(id);
            }
        } else if !self.table_registry.param_overrides_is_empty() {
            self.table_registry.param_overrides_mut().clear();
        }
        let chunks_before = self.scene.stats().chunks_emitted;
        let mut dirty_kind = self.sync_scene_for_commit(
            store,
            changes,
            vp_dirty,
            layout_ran,
            &plugin_dirty,
            base_dirty,
        );
        let (p_nodes, p_len) = focus_out.preedit;
        let mut preedit_relayout = false;
        if p_len > 0 {
            let (p_dirty, pn) = nativeview_compositor::relayout_preedit_in_scene(
                self.layout_tree.scene_mut(),
                store,
                &p_nodes[..p_len],
            );
            if pn > 0 {
                if !self.frame_hooks.is_empty() {
                    self.notify_frame_hooks_after_layout(store, false, &mut scroll_comp, &mut scroll_paint);
                }
                self.sync_layout_delta(store, &p_dirty[..pn]);
                dirty_kind = SceneDirtyKind::LayoutOrTree;
                preedit_relayout = true;
            }
        }
        if !self.frame_hooks.is_empty() {
            if !scroll_comp.is_empty() { self.update_scene_composite_nodes(store, &scroll_comp); }
            if !scroll_paint.is_empty() { self.update_scene_paint_nodes(store, &scroll_paint); }
            scroll_comp.clear();
            self.frame_hooks.take_rect_dirty(&mut scroll_comp);
            if !scroll_comp.is_empty() { self.update_scene_rect_override_nodes(store, &scroll_comp); }
            if !param_dirty.is_empty() && dirty_kind != SceneDirtyKind::LayoutOrTree {
                self.patch_scene_plugin_epoch_nodes(store, &param_dirty);
                if dirty_kind == SceneDirtyKind::None {
                    dirty_kind = SceneDirtyKind::PaintOnly;
                }
            }
            // Always consume the request; a layout/tree commit already synced the full scene.
            if self.frame_hooks.take_needs_full_sync()
                && (dirty_kind != SceneDirtyKind::LayoutOrTree || preedit_relayout)
            {
                self.sync_full_scene(store);
            }
        }
        self.param_dirty_scratch = param_dirty;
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
                chunks_delta
                    .max(changes.removed.len() as u64)
                    .max(u64::from(preedit_relayout)) as u32
            }
        };
        Ok(stats)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        self.layout_tree.drain_events(out);
        self.table_registry.drain_events(self.surface_id, out);
        if !self.table_events.is_empty() {
            out.extend_from_validated(self.table_events.as_validated());
            self.table_events.clear();
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_tree.layout_of(node_id)
    }

    #[inline]
    fn host_text_measurer(&self) -> Option<nativeview_engine::HostTextMeasurer> {
        self.layout_tree.host_text_measurer()
    }

    fn reset(&mut self) {
        self.layout_tree.reset();
        self.display_list.ops.clear();
        self.scene.clear();
        self.viewport_dirty = true;
        self.focused_node = None;
        self.preedit_measure.reset();
        self.frame_hooks.reset();
        self.table_registry.reset();
        self.table_events.clear();
        self.plugin_epochs.clear();
        self.param_dirty_scratch.clear();
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{register_core_tables, Layout, Visibility, Visual};

    use crate::SkiaBackend;

    #[test]
    fn skia_commit_never_leaks_pending_events_across_repeated_visibility_transitions() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut ch = ChangeSet::default();
        let card = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(200.0));
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(50.0))
                .height(Length::points(50.0))
                .listeners(EventSet::one(LayoutEvent::Visibility));
            tx.set_children(NodeId::ROOT, &[c]);
            tx.commit_into(&mut ch);
            c
        };
        let mut backend = SkiaBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
        backend.commit(&store, &ch).expect("commit 1");
        assert!(backend.layout_tree_mut().pending_events_mut().is_empty(), "commit_scene_with must not queue pending_events");
        let mut out = EventBatchBuf::new();
        backend.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(1), &mut out);
        assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(true));

        for i in 0..8u64 {
            let mut tx = store.tx();
            tx.edit::<Visual>(card).visibility(if i % 2 == 0 { Visibility::Hidden } else { Visibility::Visible });
            tx.commit_into(&mut ch);
            backend.commit(&store, &ch).expect("toggle commit");
            out.clear();
            backend.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(i + 2), &mut out);
            assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(i % 2 == 1));
            assert!(backend.layout_tree_mut().pending_events_mut().is_empty(), "pending_events must stay empty/bounded");
        }
    }
}
