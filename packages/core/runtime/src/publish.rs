//! Zero-copy [`NveSceneView`] publication from the active `NodeStore`: invalidation,
//! pointer-drift validation, and per-frame publish of rows, rects, slabs, tables, and resources.

use nve_abi::table::NVE_ROW_INDEX_PAGE_LEN;
use nve_abi::{
    slab_ptr, ArenaOffset, ByteLen, NveNodeRow, NveOverlayFlags, NveOverlayItem, NveSceneView,
    NveScrollOffset, NveTableCommand, NVE_RUNTIME_SCHEMA_HASH,
};
use nve_layout::ScrollOffsets;
use nve_store::{ChangeSet, NodeStore, TableSlot};
use nve_tables::tables::TopLayerState;

use crate::builder::Timer;
use crate::state::{layout_rect_to_abi, PublishedResources, SurfaceState};

impl SurfaceState {
    /// Discards the committed scene, layout caches and published delta into a new
    /// `scene_epoch` (the next commit starts from a different or reset store).
    pub(crate) fn reset_scene_epoch(&mut self) {
        self.scene_epoch = self.scene_epoch.wrapping_add(1);
        self.committed_store = 0;
        self.invalidate_published_view();
        self.delta.reset();
        self.scene.reset();
    }

    /// Called before every layout commit: the scene's caches and the published delta belong to
    /// the store they were committed from, so another store (switched, or replaced in place at
    /// the same address) starts a new epoch first.
    pub(crate) fn adopt_store(&mut self, store: &NodeStore) {
        let id = store.instance_id();
        if self.committed_store != id {
            if self.committed_store != 0 {
                self.reset_scene_epoch();
            }
            self.committed_store = id;
        }
    }

    /// Clears all borrowed pointers in `published_view` and `published_tables` so an early error,
    /// app detach/swap, or unwind can never expose dangling pointers to `scene_acquire`.
    pub(crate) fn invalidate_published_view(&mut self) {
        self.published_view = NveSceneView {
            schema_hash: NVE_RUNTIME_SCHEMA_HASH,
            frame_id: self.frame_id.raw(),
            scene_epoch: self.scene_epoch,
            ..NveSceneView::default()
        };
        self.published_resources = PublishedResources::None;
        self.published_tables.clear();
        self.published_dirty_buf.clear();
        self.delta.clear_sets();
        self.published_scroll.clear();
        self.dirty_resources.clear();
        self.published_commands.clear();
        self.published_command_bytes.clear();
        self.published_overlays.clear();
        self.metrics.dirty_nodes = 0;
    }

    /// Verifies that every borrowed slab pointer and every published `NveTableView` column pointer
    /// and row count in `published_view` still matches `store` (whose resources are `resources`).
    pub(crate) fn published_view_matches_store(
        &self,
        store: &NodeStore,
        resources: PublishedResources,
    ) -> bool {
        if self.published_resources != PublishedResources::None
            && self.published_resources != resources
        {
            return false;
        }
        let v = &self.published_view;
        if v.command_count as usize != self.published_commands.len()
            || v.commands != slab_ptr(&self.published_commands)
            || v.command_bytes_len.as_usize() != self.published_command_bytes.len()
            || v.command_bytes != slab_ptr(&self.published_command_bytes)
            || v.overlay_count as usize != self.published_overlays.len()
            || v.overlays != slab_ptr(&self.published_overlays)
            || v.top_layer_states != top_layer_states_ptr(self.scene.top_layer().states(), v.node_capacity as usize)
        {
            return false;
        }
        if v.node_capacity == 0 && v.table_count == 0 {
            return true;
        }
        let rows = store.node_rows();
        let text = store.text_slab();
        let children = store.children_slab();
        let rows_ok = v.node_capacity as usize == rows.len()
            && v.rows == slab_ptr(rows).cast::<NveNodeRow>();
        let text_ok = v.text_slab_len as usize == text.len() && v.text_slab == slab_ptr(text);
        let children_ok = v.children_slab_len as usize == children.len()
            && v.children_slab == slab_ptr(children).cast::<u32>();
        if !(rows_ok && text_ok && children_ok) {
            return false;
        }
        let (node_to_para, para_spans, para_runs, para_text) = match self.scene.paragraphs() {
            Some(p) if p.node_to_paragraph_slice().len() >= rows.len() => (
                p.node_to_paragraph_slice(),
                p.spans(),
                p.runs_slab(),
                p.text_slab(),
            ),
            _ => (&[][..], &[][..], &[][..], &[][..]),
        };
        if v.paragraph_count as usize != para_spans.len()
            || v.paragraph_run_count as usize != para_runs.len()
            || v.paragraph_text_len.as_usize() != para_text.len()
            || v.node_to_paragraph != slab_ptr(node_to_para)
            || v.paragraphs != slab_ptr(para_spans)
            || v.paragraph_runs != slab_ptr(para_runs)
            || v.paragraph_text != slab_ptr(para_text)
        {
            return false;
        }
        if v.table_count as usize != self.published_tables.len() {
            return false;
        }
        if !self.published_tables.is_empty() && v.tables != self.published_tables.as_ptr() {
            return false;
        }
        for tv in &self.published_tables {
            let Ok(slot_u8) = u8::try_from(tv.slot) else {
                return false;
            };
            let Some(t) = store.table_storage(TableSlot(slot_u8)) else {
                return false;
            };
            // The paged row index grows (and may reallocate) as rows attach.
            if tv.row_count as usize != t.row_count
                || tv.rows != slab_ptr(t.rows)
                || tv.owners != slab_ptr(t.owners)
                || tv.row_index_dir_len as usize != t.row_index_dir.len()
                || tv.row_index_dir != slab_ptr(t.row_index_dir)
                || tv.row_index_page_count as usize * NVE_ROW_INDEX_PAGE_LEN as usize
                    != t.row_index_pages.len()
                || tv.row_index_pages != slab_ptr(t.row_index_pages)
            {
                return false;
            }
        }
        true
    }

    /// Synchronizes the published rects, the exact disjoint dirty / moved / removed sets
    /// ([`crate::delta::SceneDelta`]), and `NveTableView`s directly from `store` and `self.scene`
    /// with zero heap allocations once capacities warm.
    pub(crate) fn publish_scene(
        &mut self,
        store: &NodeStore,
        resources: PublishedResources,
        changes: &ChangeSet,
        laid_out: bool,
    ) {
        let t_pub = Timer::start();
        let scene = &self.scene;
        self.delta
            .record(store, changes, scene.paragraphs(), scene.top_layer(), laid_out, |id| {
                scene.layout_of(id).map(layout_rect_to_abi)
            });

        store.publish_table_views(
            changes,
            &mut self.published_tables,
            &mut self.published_dirty_buf,
        );

        self.published_scroll.clear();
        let scroll = self.scene.scroll_offsets();
        for (node_id, (sx, sy)) in scroll.iter() {
            let (x, y) = ScrollOffsets::visual_shift_with(store, node_id, sx, sy);
            self.published_scroll.push(NveScrollOffset {
                node_id: node_id.raw(),
                x,
                y,
            });
        }
        self.published_scroll.sort_unstable_by_key(|s| s.node_id);

        // Resource ids whose bytes changed this frame (created, recycled from the free list, or an
        // ephemeral rewrite in place): host caches keyed by id drop exactly these.
        self.dirty_resources.clear();
        let store_resources = store.resources();
        self.dirty_resources.extend(
            changes
                .resources_defined
                .iter()
                .filter(|&&id| store_resources.is_live(id))
                .map(|id| id.0),
        );
        self.dirty_resources.sort_unstable();
        self.dirty_resources.dedup();

        self.published_commands.clear();
        self.published_command_bytes.clear();
        for cmd in &changes.commands {
            if !store.is_live(cmd.node) {
                continue;
            }
            let Some(key) = store.table_key(cmd.table) else {
                continue;
            };
            let payload = changes.command_payload(cmd);
            let Ok(payload_off) = u32::try_from(self.published_command_bytes.len()) else {
                continue;
            };
            let Ok(payload_len) = u32::try_from(payload.len()) else {
                continue;
            };
            if payload_off.checked_add(payload_len).is_none() {
                continue;
            }
            self.published_command_bytes.extend_from_slice(payload);
            self.published_commands.push(NveTableCommand {
                table_key_lo: key.0 as u32,
                table_key_hi: (key.0 >> 32) as u32,
                node: cmd.node,
                op: cmd.op,
                payload_off: ArenaOffset(payload_off),
                payload_len: ByteLen(payload_len),
            });
        }

        self.published_overlays.clear();
        for ro in self.scene.open_overlays() {
            let mut flags = NveOverlayFlags::NONE;
            flags.set(NveOverlayFlags::MODAL, ro.is_modal);
            flags.set(NveOverlayFlags::BACKDROP_SCRIM, ro.has_backdrop_scrim);
            flags.set(NveOverlayFlags::LIGHT_DISMISS, ro.light_dismiss);
            flags.set(NveOverlayFlags::CLOSE_ON_ESCAPE, ro.close_on_escape);
            self.published_overlays.push(NveOverlayItem {
                node_id: ro.node,
                x: ro.origin_x,
                y: ro.origin_y,
                width: ro.width,
                height: ro.height,
                flags,
                layer: ro.layer.into(),
                _pad: 0,
                backdrop_color: ro.backdrop_color.to_u32(),
                anchor_node_id: ro.anchor,
            });
        }

        let rows_slice = store.node_rows();
        let top_layer_states = top_layer_states_ptr(self.scene.top_layer().states(), rows_slice.len());
        let text_slab = store.text_slab();
        let children_slab = store.children_slab();
        if let Some(p) = self.scene.paragraphs_mut() {
            p.ensure_capacity(rows_slice.len());
        }
        let (node_to_para, para_spans, para_runs, para_text) = match self.scene.paragraphs() {
            Some(p) if p.node_to_paragraph_slice().len() >= rows_slice.len() => (
                p.node_to_paragraph_slice(),
                p.spans(),
                p.runs_slab(),
                p.text_slab(),
            ),
            _ => (&[][..], &[][..], &[][..], &[][..]),
        };
        let node_to_paragraph = slab_ptr(node_to_para);

        self.published_view = NveSceneView {
            schema_hash: NVE_RUNTIME_SCHEMA_HASH,
            frame_id: self.frame_id.raw(),
            node_capacity: rows_slice.len() as u32,
            dirty_count: self.delta.dirty.len() as u32,
            removed_count: self.delta.removed.len() as u32,
            text_slab_len: text_slab.len() as u32,
            children_slab_len: children_slab.len() as u32,
            table_count: self.published_tables.len() as u32,
            scroll_count: self.published_scroll.len() as u32,
            scene_epoch: self.scene_epoch,
            dirty_resource_count: self.dirty_resources.len() as u32,
            moved_count: self.delta.moved.len() as u32,
            paragraph_count: para_spans.len() as u32,
            paragraph_run_count: para_runs.len() as u32,
            paragraph_text_len: nve_abi::ByteLen(para_text.len() as u32),
            command_count: self.published_commands.len() as u32,
            command_bytes_len: ByteLen(self.published_command_bytes.len() as u32),
            overlay_count: self.published_overlays.len() as u32,
            // `NodeRow` and `NveNodeRow` are locked bit-for-bit identical in `nve_store::node_row`.
            rows: slab_ptr(rows_slice).cast::<NveNodeRow>(),
            rects: slab_ptr(&self.delta.rects),
            text_slab: slab_ptr(text_slab),
            // `NodeId` is `#[repr(transparent)]` over `u32`.
            children_slab: slab_ptr(children_slab).cast::<u32>(),
            dirty_indices: slab_ptr(&self.delta.dirty),
            removed_ids: slab_ptr(&self.delta.removed),
            tables: slab_ptr(&self.published_tables),
            scroll_offsets: slab_ptr(&self.published_scroll),
            dirty_resources: slab_ptr(&self.dirty_resources),
            moved_indices: slab_ptr(&self.delta.moved),
            node_to_paragraph,
            paragraphs: slab_ptr(para_spans),
            paragraph_runs: slab_ptr(para_runs),
            paragraph_text: slab_ptr(para_text),
            commands: slab_ptr(&self.published_commands),
            command_bytes: slab_ptr(&self.published_command_bytes),
            overlays: slab_ptr(&self.published_overlays),
            top_layer_states,
        };

        self.published_resources = resources;
        self.metrics.frame_id = self.frame_id.raw();
        self.metrics.publish_us = t_pub.elapsed_us();
        self.metrics.dirty_nodes = self.delta.dirty.len() as u32;
        if laid_out || !changes.created.is_empty() || !changes.removed.is_empty() {
            self.metrics.live_nodes = store.stats().live_nodes as u32;
        }
        self.needs_publish = false;
    }
}

/// `NveSceneView::top_layer_states`: the layout engine's `TopLayerIndex::states()` column itself
/// (`#[repr(u8)]` discriminants are the `NVE_TOP_LAYER_STATE_*` values), zero-copy. The index
/// covers every store slot after each commit; were it ever shorter than `capacity`, the view gets
/// a null slab that every reader rejects (`NullSlab`) instead of an over-read.
fn top_layer_states_ptr(states: &[TopLayerState], capacity: usize) -> *const u8 {
    debug_assert!(states.len() >= capacity, "TopLayerIndex must cover every store slot");
    if capacity == 0 || states.len() < capacity {
        return core::ptr::null();
    }
    slab_ptr(states).cast::<u8>()
}
