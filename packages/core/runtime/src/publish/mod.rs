//! Zero-copy [`NvSceneView`] publication from the active `NodeStore`: invalidation,
//! pointer-drift validation, and per-frame publish of rows, rects, slabs, tables, and resources.

mod cascade;
mod commit;
mod hit;
mod override_resources;
mod overrides;
mod rect_shadow;
mod scroll_containers;
mod shadow;
mod top_layer;
pub(crate) use hit::PublishHitOverrides;
pub(crate) use override_resources::OverrideResources;
pub(crate) use overrides::PublishOverrideBuffers;
pub(crate) use scroll_containers::{LayoutEpochs, ScrollContainerIndex};
pub(crate) use top_layer::TopLayerShadow;

use nativeview_abi::table::NV_ROW_INDEX_PAGE_LEN;
use nativeview_abi::{
    slab_ptr, NvNodeRow, NvSceneView, NvScrollOffset, NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_layout::ScrollOffsets;
use nativeview_store::{ChangeSet, NodeStore, TableSlot};

use crate::builder::Timer;
use crate::state::{PublishedResources, SurfaceState};

/// One frame's publish inputs: the changes it committed and how its layout went.
#[derive(Clone, Copy)]
pub(crate) struct PublishFrame<'a> {
    /// Every change committed since the last publish.
    pub(crate) changes: &'a ChangeSet,
    /// Whether any layout pass ran for this frame.
    pub(crate) laid_out: bool,
    /// Whether the frame's last layout pass ran (Pass 0's carried sets cover the earlier ones).
    pub(crate) latest_layout_ran: bool,
    /// `NV_LAYOUT_FLAG_*` bits reported to layout tick hooks.
    pub(crate) layout_flags: u32,
    /// Host frame time; `None` reads the host clock.
    pub(crate) now_ms: Option<u64>,
}

/// Returns `true` when `(ptr, count)` is either empty (`count == 0 && ptr.is_null()`) or lies
/// strictly within `slice` (aligned to `T`).
#[inline]
fn ptr_range_in_slice<T>(ptr: *const T, count: u32, slice: &[T]) -> bool {
    let n = count as usize;
    if n == 0 {
        return ptr.is_null();
    }
    if ptr.is_null() || slice.is_empty() {
        return false;
    }
    let elem = core::mem::size_of::<T>();
    let base = slice.as_ptr() as usize;
    let Some(end) = base.checked_add(slice.len().saturating_mul(elem)) else {
        return false;
    };
    let p = ptr as usize;
    let Some(byte_len) = n.checked_mul(elem) else {
        return false;
    };
    p >= base
        && (p - base).is_multiple_of(elem)
        && p.checked_add(byte_len).is_some_and(|p_end| p_end <= end)
}

impl SurfaceState {
    /// The host's current `tick_ex` time (extrapolated between ticks, see
    /// [`crate::input::HostClock`]), never behind the tick hooks' clock.
    pub(crate) fn host_now_ms(&self) -> u64 {
        let hooks = self.tick_hooks.last_now_ms().unwrap_or(0);
        self.host_clock.now_ms().map_or(hooks, |host| host.max(hooks))
    }

    /// Discards the committed scene, layout caches and published delta into a new
    /// `scene_epoch` (the next commit starts from a different or reset store).
    pub(crate) fn reset_scene_epoch(&mut self) {
        self.scene_epoch = self.scene_epoch.wrapping_add(1);
        self.committed_store = 0;
        self.invalidate_published_view();
        self.override_buffers.reset_cache();
        self.override_resources.clear_all_cascade();
        self.top_layer_shadow.reset();
        self.hit_overrides_fingerprint = 0;
        self.hit_overrides_epoch = self.hit_overrides_epoch.wrapping_add(1).max(1);
        self.delta.reset();
        self.pass0_delta_carry.clear();
        self.scroll_containers.reset();
        self.published_facts.reset_derived();
        self.tick_hooks.on_scene_reset();
        if let Some(scene) = self.scene.as_mut() {
            scene.reset();
        }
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
        self.sync_keyed_measure_hooks(store);
    }

    /// Synchronizes host-registered `Key64`-keyed leaf-measurement hooks onto whichever static or
    /// dynamically decoded `TableSlot`s carry matching table keys in `store` (0-alloc steady state).
    pub(crate) fn sync_keyed_measure_hooks(&mut self, store: &NodeStore) {
        if self.keyed_measure_hooks.is_empty() && self.keyed_measure_bound_slots == 0 {
            return;
        }
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let mut present_mask = 0u128;
        for slot in store.table_slots() {
            present_mask |= slot.bit();
        }
        let store_id = store.instance_id();
        if self.keyed_measure_store_id == store_id && self.keyed_measure_seen_slots == present_mask {
            return;
        }
        let store_changed = self.keyed_measure_store_id != store_id;
        let mut prev_bound = self.keyed_measure_bound_slots;
        let mut new_bound = 0u128;
        for slot in store.table_slots() {
            let Some(key) = store.table_key(slot) else {
                continue;
            };
            if let Some(entry) = self.keyed_measure_hooks.iter().find(|e| e.key == key) {
                let bit = slot.bit();
                if store_changed || (self.keyed_measure_bound_slots & bit) == 0 {
                    let hook = (entry.make)(slot);
                    let _ = scene.register_measure_hook(slot, hook);
                }
                new_bound |= bit;
                prev_bound &= !bit;
            }
        }
        for stale in nativeview_store::TableSet(prev_bound).iter_slots() {
            let _ = scene.unregister_measure_hook(stale);
        }
        self.keyed_measure_bound_slots = new_bound;
        self.keyed_measure_seen_slots = present_mask;
        self.keyed_measure_store_id = store_id;
    }

    /// Clears all borrowed pointers in `published_view` and `published_tables` so an early error,
    /// app detach/swap, or unwind can never expose dangling pointers to `scene_acquire`.
    pub(crate) fn invalidate_published_view(&mut self) {
        let (facts, fact_count) = self.published_facts.publish(None, None, 0);
        self.published_view = NvSceneView {
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            frame_id: self.frame_id.raw(),
            scene_epoch: self.scene_epoch,
            facts,
            fact_count,
            ..NvSceneView::default()
        };
        self.published_resources = PublishedResources::None;
        self.published_tables.clear();
        self.published_dirty_buf.clear();
        self.override_buffers.clear_published();
        self.delta.clear_sets();
        self.published_scroll.clear();
        self.dirty_resources.clear();
        self.published_overlays.clear();
        self.metrics.dirty_nodes = 0;
    }

    /// Verifies that every borrowed slab pointer and every published `NvTableView` column pointer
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
        let Some(scene) = self.scene.as_ref() else {
            return v.node_capacity == 0
                && v.table_count == 0
                && self.published_facts.matches_empty(v.facts, v.fact_count);
        };
        if v.overlay_count as usize != self.published_overlays.len()
            || v.overlays != slab_ptr(&self.published_overlays)
            || !self.published_facts.matches(
                v.facts,
                v.fact_count,
                crate::scene_facts::FactFrame {
                    scene,
                    store,
                    box_kinds: &self.delta.box_kinds,
                    has_keydown_default_action: self
                        .default_actions
                        .kinds_mask()
                        .contains(nativeview_abi::InteractionEvent::KeyDown),
                    top_layer_states: self.top_layer_shadow.states(scene),
                },
                v.node_capacity as usize,
            )
        {
            return false;
        }
        if v.node_capacity == 0 && v.table_count == 0 {
            return true;
        }
        let rows = store.node_rows();
        let text = store.text_slab();
        let children = store.children_slab();
        let rows_ok = (v.node_capacity as usize == rows.len()
            && v.rows == slab_ptr(rows).cast::<NvNodeRow>())
            || self.override_buffers.matches_rows(v.rows, v.node_capacity);
        let rects_ok = (v.node_capacity as usize == self.delta.rects.len()
            && v.rects == slab_ptr(&self.delta.rects))
            || self.override_buffers.matches_rects(v.rects, v.node_capacity);
        let text_ok = v.text_slab_len as usize == text.len()
            && v.text_slab == slab_ptr(text)
            && v.text_slab_epoch == store.text_slab_epoch();
        let children_ok = v.children_slab_len as usize == children.len()
            && v.children_slab == slab_ptr(children).cast::<u32>();
        if !(rows_ok && rects_ok && text_ok && children_ok) {
            return false;
        }
        let (node_to_para, para_spans, para_runs, para_text, para_epoch) = match scene.paragraphs() {
            Some(p) if p.node_to_paragraph_slice().len() >= rows.len() => (
                p.node_to_paragraph_slice(),
                p.spans(),
                p.runs_slab(),
                p.text_slab(),
                p.epoch(),
            ),
            _ => (&[][..], &[][..], &[][..], &[][..], 0u64),
        };
        if v.paragraph_count as usize != para_spans.len()
            || v.paragraph_run_count as usize != para_runs.len()
            || v.paragraph_text_len.as_usize() != para_text.len()
            || v.paragraph_epoch != para_epoch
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
        if v.param_override_count as usize != self.publish_overrides.param_overrides.len()
            || v.param_overrides != slab_ptr(&self.publish_overrides.param_overrides)
        {
            return false;
        }
        let override_dirty = self.override_buffers.dirty_buf();
        for tv in &self.published_tables {
            let dirty_ok = ptr_range_in_slice(
                tv.dirty_owners,
                tv.dirty_count,
                &self.published_dirty_buf,
            ) || ptr_range_in_slice(tv.dirty_owners, tv.dirty_count, override_dirty);
            let detached_ok = ptr_range_in_slice(
                tv.detached_owners,
                tv.detached_count,
                &self.published_dirty_buf,
            ) || ptr_range_in_slice(tv.detached_owners, tv.detached_count, override_dirty);
            if !(dirty_ok && detached_ok) {
                return false;
            }
            if let Some(shadow_ok) = self.override_buffers.matches_table(tv) {
                if !shadow_ok {
                    return false;
                }
                continue;
            }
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
                || tv.row_index_page_count as usize * NV_ROW_INDEX_PAGE_LEN as usize
                    != t.row_index_pages.len()
                || tv.row_index_pages != slab_ptr(t.row_index_pages)
            {
                return false;
            }
        }
        true
    }

    /// Refreshes `scroll_containers` incrementally (O(1) skip on paint-only commits,
    /// O(dirty + |scroll containers|) on layout/scroll/cascade changes, zero allocs once warm).
    pub(crate) fn refresh_scroll_containers(&mut self, store: &NodeStore, changes: Option<&ChangeSet>) {
        let Some(scene) = self.scene.as_ref() else {
            self.scroll_containers.reset();
            return;
        };
        let epochs = LayoutEpochs {
            rects: self.delta.rects_epoch,
            box_kinds: self.delta.box_kinds_epoch,
            layout_presence: self.delta.layout_presence_epoch,
        };
        let (_, layout_box_kinds) = self.delta.prepare_layout_box_kinds(store, scene);
        self.scroll_containers.refresh(store, scene, layout_box_kinds, epochs, changes);
    }

    /// Synchronizes the published rects, the exact disjoint dirty / moved / removed sets
    /// ([`crate::delta::SceneDelta`]), and `NvTableView`s directly from `store` and `self.scene`
    /// with zero heap allocations once capacities warm.
    pub(crate) fn publish_scene(
        &mut self,
        store: &NodeStore,
        resources: PublishedResources,
        changes: &ChangeSet,
        laid_out: bool,
        layout_flags: u32,
        now_ms: Option<u64>,
    ) {
        self.pass0_delta_carry.clear();
        let frame = PublishFrame { changes, laid_out, latest_layout_ran: laid_out, layout_flags, now_ms };
        self.publish_scene_with_carry(store, resources, frame);
    }

    pub(crate) fn publish_scene_with_carry(
        &mut self,
        store: &NodeStore,
        resources: PublishedResources,
        frame: PublishFrame<'_>,
    ) {
        let PublishFrame { changes, laid_out, latest_layout_ran, layout_flags, now_ms } = frame;
        if self.scene.is_none() {
            self.pass0_delta_carry.clear();
            self.needs_publish = false;
            return;
        }
        let t_pub = Timer::start();
        let eff_now_ms = now_ms.unwrap_or_else(|| self.host_now_ms());
        {
            let scene = self.scene.as_mut().expect("checked scene.is_some()");
            self.delta.record_with_carry(
                store,
                changes,
                scene,
                laid_out,
                latest_layout_ran,
                &self.pass0_delta_carry,
            );
            if laid_out && !self.tick_hooks.is_empty() {
                let (rects, box_kinds) = self.delta.prepare_layout_box_kinds(store, scene);
                self.tick_hooks
                    .notify_layout(store, rects, box_kinds, layout_flags, eff_now_ms);
            }
        }
        if !self.tick_hooks.is_empty() {
            self.refresh_scroll_containers(store, Some(changes));
        }
        let scene = self.scene.as_mut().expect("checked scene.is_some()");

        self.published_scroll.clear();
        let scroll = scene.scroll_offsets();
        for (node_id, (sx, sy)) in scroll.iter() {
            self.published_scroll.push(NvScrollOffset {
                node_id: node_id.raw(),
                x: sx,
                y: sy,
            });
        }
        self.published_scroll.sort_unstable_by_key(|s| s.node_id);
        if !self.tick_hooks.is_empty() {
            self.tick_hooks.notify_scroll(
                store,
                &self.published_scroll,
                self.scroll_containers.as_slice(),
                eff_now_ms,
            );
        }
        for entry in &mut self.published_scroll {
            if let Some(node_id) = nativeview_abi::NodeId::from_raw(entry.node_id) {
                let (x, y) = ScrollOffsets::visual_shift_with(store, node_id, entry.x, entry.y);
                entry.x = x;
                entry.y = y;
            }
        }

        self.tick_hooks
            .collect_publish_overrides(&mut self.publish_overrides);
        self.publish_overrides.finalize_param_overrides();
        self.override_resources.materialize(&mut self.publish_overrides);

        store.publish_table_views(
            changes,
            &mut self.published_tables,
            &mut self.published_dirty_buf,
        );
        let (published_rows_ptr, published_rects_ptr) = self.override_buffers.apply(
            store,
            scene,
            changes,
            &self.publish_overrides,
            &mut self.override_resources,
            &mut self.published_tables,
            &mut self.delta,
        );
        self.override_buffers
            .apply_param_overrides(store, &self.publish_overrides, &mut self.delta);
        self.pass0_delta_carry.clear();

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
        self.dirty_resources.extend_from_slice(self.override_resources.rewritten());
        self.dirty_resources.sort_unstable();
        self.dirty_resources.dedup();

        self.published_overlays.clear();
        self.published_overlays
            .extend(scene.open_overlays().iter().map(|ro| ro.overlay_item()));
        self.top_layer_shadow.apply(
            store,
            scene,
            &self.publish_overrides,
            &self.override_buffers,
            &mut self.delta,
            &mut self.published_overlays,
        );
        let fp = hit::stacking_override_fingerprint(&self.publish_overrides, &self.top_layer_shadow);
        if fp != self.hit_overrides_fingerprint {
            self.hit_overrides_fingerprint = fp;
            self.hit_overrides_epoch = self.hit_overrides_epoch.wrapping_add(1).max(1);
        }

        let rows_slice = store.node_rows();
        let frame = crate::scene_facts::FactFrame {
            scene,
            store,
            box_kinds: &self.delta.box_kinds,
            has_keydown_default_action: self
                .default_actions
                .kinds_mask()
                .contains(nativeview_abi::InteractionEvent::KeyDown),
            top_layer_states: self.top_layer_shadow.states(scene),
        };
        let (facts, fact_count) =
            self.published_facts.publish(Some(frame), Some(changes), rows_slice.len());
        for &index in self.published_facts.flipped() {
            if let Some(id) = store.id_at(index as usize) {
                self.delta.mark_dirty_node(store, id);
            }
        }
        scene.mark_published();
        let text_slab = store.text_slab();
        let text_slab_epoch = store.text_slab_epoch();
        let children_slab = store.children_slab();
        if let Some(p) = scene.paragraphs_mut() {
            p.ensure_capacity(rows_slice.len());
        }
        let (node_to_para, para_spans, para_runs, para_text, paragraph_epoch) =
            match scene.paragraphs() {
                Some(p) if p.node_to_paragraph_slice().len() >= rows_slice.len() => (
                    p.node_to_paragraph_slice(),
                    p.spans(),
                    p.runs_slab(),
                    p.text_slab(),
                    p.epoch(),
                ),
                _ => (&[][..], &[][..], &[][..], &[][..], 0u64),
            };
        let node_to_paragraph = slab_ptr(node_to_para);

        self.published_view = NvSceneView {
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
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
            paragraph_text_len: nativeview_abi::ByteLen(para_text.len() as u32),
            overlay_count: self.published_overlays.len() as u32,
            text_slab_epoch,
            paragraph_epoch,
            // `NodeRow` and `NvNodeRow` are locked bit-for-bit identical in `nativeview_store::node_row`.
            rows: published_rows_ptr,
            rects: published_rects_ptr,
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
            overlays: slab_ptr(&self.published_overlays),
            facts,
            fact_count,
            compositor_animation_count: self.publish_overrides.compositor_animations.len() as u32,
            compositor_animations: slab_ptr(&self.publish_overrides.compositor_animations),
            anim_keyframes: slab_ptr(&self.publish_overrides.anim_keyframes),
            anim_keyframe_count: self.publish_overrides.anim_keyframes.len() as u32,
            param_override_count: self.publish_overrides.param_overrides.len() as u32,
            param_overrides: slab_ptr(&self.publish_overrides.param_overrides),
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

#[cfg(test)]
mod publish_guard_tests {
    use crate::RuntimeBuilder;
    use nativeview_engine::Viewport;
    use nativeview_store::wire::WireEncoder;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
    use nativeview_tables::tables::{Layout, Visual};

    #[test]
    fn published_view_matches_store_rejects_drifted_dirty_and_detached_owner_pointers() {
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport {
                width: 200.0,
                height: 200.0,
                scale_factor: 1.0,
            })
            .build();
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut enc = WireEncoder::default();
        let mut buf = Vec::new();
        let (a, b) = {
            let mut tx = src.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.edit::<Layout>(a).width(nativeview_store::Length::points(20.0));
            tx.edit::<Visual>(a).opacity(0.5);
            tx.edit::<Visual>(b).opacity(0.8);
            tx.commit_into(&mut changes);
            enc.encode(&src, &changes, &mut buf);
            rt.submit_nv02(&buf).expect("frame 1");
            (a, b)
        };
        // Frame 2: edit `a` (dirty) and detach `b` (detached) on Visual.
        {
            let mut tx = src.tx();
            tx.edit::<Visual>(a).opacity(0.25);
            tx.detach::<Visual>(b);
            tx.commit_into(&mut changes);
            buf.clear();
            enc.encode(&src, &changes, &mut buf);
            rt.submit_nv02(&buf).expect("frame 2");
        }
        rt.with_write(|inner| {
            assert!(inner.published_view_is_current());

            let vis_idx = inner
                .state
                .published_tables
                .iter()
                .position(|tv| tv.slot == Visual::slot().0 as u32)
                .expect("Visual published");
            assert!(inner.state.published_tables[vis_idx].dirty_count > 0);
            assert!(inner.state.published_tables[vis_idx].detached_count > 0);

            let external = [NodeId::ROOT];
            let orig_dirty = inner.state.published_tables[vis_idx].dirty_owners;
            inner.state.published_tables[vis_idx].dirty_owners = external.as_ptr();
            assert!(
                !inner.published_view_is_current(),
                "drifted dirty_owners pointer outside published_dirty_buf must be rejected"
            );
            inner.state.published_tables[vis_idx].dirty_owners = orig_dirty;
            assert!(inner.published_view_is_current());

            let orig_detached = inner.state.published_tables[vis_idx].detached_owners;
            inner.state.published_tables[vis_idx].detached_owners = external.as_ptr();
            assert!(
                !inner.published_view_is_current(),
                "drifted detached_owners pointer outside published_dirty_buf must be rejected"
            );
            inner.state.published_tables[vis_idx].detached_owners = orig_detached;
            assert!(inner.published_view_is_current());
            Ok(())
        })
        .expect("with_write");
    }
}
