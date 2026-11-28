//! Incremental `COMPOSITE` and structural `LAYOUT` sync passes for [`super::CompositorScene`]
//! backed by [`nve_layout::StackingPlan`]. Dirty-only `PAINT` sync lives in `sync_dirty.rs`.

use nve_backend_headless::HeadlessBackend;
use nve_layout::{
    is_overlay_closed, resolve_node_sc_state, InspectorHeatTracker, SceneStackingStyleSource,
    ScopeIdx, ScopeKind, StackingStyleSource, StoreLayoutEngine,
};
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::snapshots::VisualSnapshot;
use nve_tables::tables::{Display, Isolation, Position, TextInput};

use super::chunks::{CHUNK_IS_REAL_SC, CHUNK_LIVE};
use super::emit::{compute_inherit_hash, SceneSyncEnv};
use super::paragraph_arena::lift_inline_to_paragraph;
use super::emit_helpers::get_or_alloc_chunk;
use super::property_tree::ChunkIdx;
use super::{CompositorScene, SceneDirtyKind};
use crate::display_list::{
    is_node_display_contents_effective, is_node_display_none_effective, resolve_node_text_style,
};
use crate::frame_hook::SkiaFrameHooks;

/// [`StackingStyleSource`] layering `StateRules` and live [`SkiaFrameHooks`] (animated opacity &
/// transforms) over `NodeStore`.
pub(crate) struct SkiaStackingStyleSource<'a, L: StoreLayoutEngine> {
    layout_tree: &'a HeadlessBackend<L>,
    frame_hooks: &'a SkiaFrameHooks,
}

impl<'a, L: StoreLayoutEngine> SkiaStackingStyleSource<'a, L> {
    #[inline]
    pub(crate) fn new(
        layout_tree: &'a HeadlessBackend<L>,
        frame_hooks: &'a SkiaFrameHooks,
    ) -> Self {
        Self {
            layout_tree,
            frame_hooks,
        }
    }

    #[inline]
    fn base_source(
        &self,
    ) -> SceneStackingStyleSource<
        'a,
        impl Fn(NodeId, Option<nve_tables::transform::Transform2D>) -> Option<nve_tables::transform::Transform2D>
            + 'a,
    > {
        let hooks = self.frame_hooks;
        SceneStackingStyleSource {
            interaction: self.layout_tree.interaction_tracker(),
            resolve_transform: move |id, base| hooks.resolve_transform(id, base),
        }
    }
}

impl<L: StoreLayoutEngine> StackingStyleSource for SkiaStackingStyleSource<'_, L> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        self.base_source().is_display_none(store, id)
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        self.base_source().is_display_contents(store, id)
    }

    #[inline]
    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display {
        self.base_source().display_of(store, id)
    }

    #[inline]
    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position {
        self.base_source().position_of(store, id)
    }

    #[inline]
    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32> {
        self.base_source().z_index_of(store, id)
    }

    #[inline]
    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32 {
        let base_op = self.base_source().opacity_of(store, id);
        if self.frame_hooks.is_empty() {
            return base_op;
        }
        let mut snap = VisualSnapshot {
            opacity: base_op,
            ..VisualSnapshot::default()
        };
        self.frame_hooks.apply_visual(id, &mut snap);
        snap.opacity
    }

    #[inline]
    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation {
        self.base_source().isolation_of(store, id)
    }

    #[inline]
    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool {
        self.base_source().has_transform(store, id)
    }

    #[inline]
    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool {
        self.base_source()
            .visibility_hidden(store, id, inherited_hidden)
    }

    #[inline]
    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool {
        self.base_source().clips_overflow(store, id)
    }

    #[inline]
    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool {
        self.base_source().is_scrollable(store, id)
    }
}

impl CompositorScene {
    #[inline]
    pub(super) fn begin_dirty_queue(&mut self) {
        self.dirty_nodes_scratch.clear();
        self.dirty_epoch = self.dirty_epoch.wrapping_add(1).max(1);
    }

    #[inline]
    pub(super) fn enqueue_dirty(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.dirty_queued_marks.len() {
            self.dirty_queued_marks.resize(idx + 1, 0);
        }
        if self.dirty_queued_marks[idx] != self.dirty_epoch {
            self.dirty_queued_marks[idx] = self.dirty_epoch;
            self.dirty_nodes_scratch.push(id);
        }
    }

    #[inline]
    pub(super) fn mark_dirty_done(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.dirty_done_marks.len() {
            self.dirty_done_marks.resize(idx + 1, 0);
        }
        self.dirty_done_marks[idx] = self.dirty_epoch;
    }

    #[inline]
    pub(super) fn enqueue_dirty_child(&mut self, child_id: NodeId) {
        let idx = child_id.index();
        if idx >= self.dirty_queued_marks.len() {
            self.dirty_queued_marks.resize(idx + 1, 0);
        }
        let queued = self.dirty_queued_marks[idx] == self.dirty_epoch;
        let done = self
            .dirty_done_marks
            .get(idx)
            .copied()
            .unwrap_or(0)
            == self.dirty_epoch;
        if !queued || done {
            self.dirty_queued_marks[idx] = self.dirty_epoch;
            if idx < self.dirty_done_marks.len() {
                self.dirty_done_marks[idx] = 0;
            }
            self.dirty_nodes_scratch.push(child_id);
        }
    }

    #[inline]
    pub(super) fn begin_resort_scopes(&mut self) {
        self.resort_scopes_scratch.clear();
        self.resort_scope_epoch = self.resort_scope_epoch.wrapping_add(1).max(1);
    }

    #[inline]
    pub(super) fn enqueue_resort_scope(&mut self, scope: ScopeIdx) {
        let idx = scope.index();
        if idx >= self.resort_scope_marks.len() {
            self.resort_scope_marks.resize(idx + 1, 0);
        }
        if self.resort_scope_marks[idx] != self.resort_scope_epoch {
            self.resort_scope_marks[idx] = self.resort_scope_epoch;
            self.resort_scopes_scratch.push(scope);
        }
    }

    #[inline]
    pub(super) fn flush_resort_scopes(&mut self) {
        for i in 0..self.resort_scopes_scratch.len() {
            let scope = self.resort_scopes_scratch[i];
            self.stacking.resort_scope_in_place(scope);
        }
    }

    /// Rebuilds [`Self::stacking`] in-place (0 steady-state allocations) and stamps
    /// `CHUNK_IS_REAL_SC` on every live chunk matching a `RealStackingContext` scope.
    pub(super) fn rebuild_stacking_plan<L: StoreLayoutEngine>(&mut self, env: &SceneSyncEnv<'_, L>) {
        let style_src = SkiaStackingStyleSource::new(env.layout_tree, env.frame_hooks);
        self.stacking
            .build(env.store, env.layout_tree.scene().open_overlays(), &style_src);
        for meta in &mut self.chunks {
            meta.flags &= !CHUNK_IS_REAL_SC;
        }
        for i in 0..self.stacking.scopes.len() {
            let sc = self.stacking.scopes[i];
            if sc.kind == ScopeKind::RealStackingContext
                && let Some(cidx) = self.live_chunk_idx(sc.node_id)
            {
                self.chunks[cidx.index()].flags |= CHUNK_IS_REAL_SC;
            }
        }
        // Pre-warm resort scratch so even the first COMPOSITE z-index reorder allocates 0 bytes.
        if self.resort_scope_marks.len() < self.stacking.scopes.len() {
            self.resort_scope_marks.resize(self.stacking.scopes.len(), 0);
        }
        if self.resort_scopes_scratch.capacity() < 4 {
            self.resort_scopes_scratch.reserve(4);
        }
    }

    /// Applies 120 Hz `COMPOSITE` property updates (`opacity`, `Transform`, `z_index`, `isolation`)
    /// to `nodes` with zero op emission and zero steady-state allocations, updating or rebuilding
    /// `StackingPlan` on SC/transform transitions.
    fn apply_composite_nodes_inner<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        nodes: &[NodeId],
    ) {
        self.begin_resort_scopes();
        let style_src = SkiaStackingStyleSource::new(env.layout_tree, env.frame_hooks);
        let mut needs_stacking_rebuild = false;
        for &id in nodes {
            let Some(cidx) = self.live_chunk_idx(id) else {
                continue;
            };
            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);
            self.props.effects[cidx.index()].opacity = style.opacity;

            let tf = &mut self.props.transforms[cidx.index()];
            let was_has_tf = tf.has_transform();
            let is_top_layer = tf.is_top_layer();
            let eff_tf = env.frame_hooks.resolve_transform(
                id,
                env.layout_tree.effective_transform(env.store, id),
            );
            tf.set_transform(eff_tf);

            let was_real_sc = self.chunks[cidx.index()].is_real_sc();
            let (is_real_sc, sc_z, has_tf) =
                resolve_node_sc_state(env.store, &style_src, id, is_top_layer);
            if was_real_sc != is_real_sc || was_has_tf != has_tf {
                needs_stacking_rebuild = true;
            } else if is_real_sc
                && let Some(owner_scope) = self.stacking.update_sc_item_z(id, sc_z)
            {
                self.enqueue_resort_scope(owner_scope);
            }
        }
        if needs_stacking_rebuild {
            self.rebuild_stacking_plan(env);
        } else {
            self.flush_resort_scopes();
        }
    }

    pub(super) fn sync_composite_from_changes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
    ) {
        self.apply_composite_nodes_inner(env, &changes.touched);
    }

    /// O(dirty) 120 Hz property update for opacity/transform animations (zero op emission, 0 alloc),
    /// maintaining exact `StackingPlan` parity across SC/transform transitions.
    pub(crate) fn update_composite_nodes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        nodes: &[NodeId],
        refresh_overlays: bool,
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        self.apply_composite_nodes_inner(env, nodes);
        if refresh_overlays {
            let _ = self.refresh_top_layer_overlays(env);
        }
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
        self.stats.composite_fast_paths += 1;
    }

    pub(super) fn sync_reconciled_scrolls<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
    ) {
        let changed = env.layout_tree.scene().last_reconciled_scroll_nodes();
        for &sid in changed {
            let (sx, sy) = env.layout_tree.scene().scroll_offset(sid);
            let _ = self.update_scroll(env, sid, sx, sy);
        }
    }

    pub(super) fn sync_full_tree<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[NodeId],
        force_reemit: bool,
        include_dirty_scratch: bool,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
    ) {
        self.live_epoch = self.live_epoch.wrapping_add(1).max(1);
        let cur_epoch = self.live_epoch;
        self.touched_epoch = self.touched_epoch.wrapping_add(1).max(1);
        let cur_touched = self.touched_epoch;

        let mark_touched = |marks: &mut Vec<u64>, id: NodeId, epoch: u64| {
            let idx = id.index();
            if idx >= marks.len() {
                marks.resize(idx + 1, 0);
            }
            marks[idx] = epoch;
        };
        for id in changes
            .touched
            .iter()
            .copied()
            .chain(changes.created.iter().copied())
            .chain(changes.commands.iter().map(|c| c.node))
            .chain(plugin_dirty_nodes.iter().copied())
        {
            if let Some(t) = lift_inline_to_paragraph(env, id) {
                mark_touched(&mut self.touched_epoch_marks, t, cur_touched);
            }
        }
        if let Some(paras) = env.layout_tree.scene().paragraphs() {
            for &pid in paras
                .dirty_layout_paragraphs()
                .iter()
                .chain(paras.dirty_paint_paragraphs())
            {
                mark_touched(&mut self.touched_epoch_marks, pid, cur_touched);
            }
        }
        if include_dirty_scratch {
            for i in 0..self.dirty_nodes_scratch.len() {
                let id = self.dirty_nodes_scratch[i];
                mark_touched(&mut self.touched_epoch_marks, id, cur_touched);
            }
        }

        self.props.sticky_chunks.clear();
        self.props.top_layer_chunks.clear();
        self.props.scrolls.clear();
        self.walk_scratch.clear();
        self.resort_scopes_scratch.clear();

        if !env.store.is_live(NodeId::ROOT)
            || is_node_display_none_effective(env.store, env.layout_tree, NodeId::ROOT)
            || env.layout_tree.layout_of(NodeId::ROOT).is_none()
        {
            self.clear();
            self.initialized = true;
            return;
        }

        let force_reemit_all = force_reemit
            || !self.initialized
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty();

        if force_reemit_all {
            self.arenas.clear();
            for meta in &mut self.chunks {
                meta.shadow_start = 0;
                meta.shadow_len = 0;
                meta.op_start = 0;
                meta.op_len = 0;
                meta.fg_op_offset = 0;
            }
        }

        self.walk_scratch
            .push((NodeId::ROOT, ChunkIdx::NONE, false, None));

        let mut root_chunk = ChunkIdx::NONE;
        let style_src = SkiaStackingStyleSource::new(env.layout_tree, env.frame_hooks);

        while let Some((id, mut parent_chunk, mut inherited_hidden, mut parent_text)) =
            self.walk_scratch.pop()
        {
            if env.store.is_inline(id)
                || is_node_display_none_effective(env.store, env.layout_tree, id)
                || is_overlay_closed(env.store, id)
            {
                continue;
            }
            let is_top_layer = env.layout_tree.scene().resolved_overlay(id).is_some();
            if is_top_layer {
                parent_chunk = ChunkIdx::NONE;
                inherited_hidden = false;
                parent_text = None;
            }

            if !is_top_layer && is_node_display_contents_effective(env.store, env.layout_tree, id) {
                let mut style = env.layout_tree.effective_visual(env.store, id);
                env.frame_hooks.apply_visual(id, &mut style);
                let effective_hidden =
                    style_src.visibility_hidden(env.store, id, inherited_hidden);
                let resolved_text = resolve_node_text_style(
                    env.store,
                    env.layout_tree,
                    env.frame_hooks,
                    id,
                    &style,
                    parent_text,
                );
                for &child_id in env.store.children(id).iter().rev() {
                    self.walk_scratch.push((
                        child_id,
                        parent_chunk,
                        effective_hidden,
                        Some(resolved_text),
                    ));
                }
                continue;
            }

            let Some(base_rect) = env.layout_tree.layout_of(id) else {
                continue;
            };

            let (cidx, is_new) = get_or_alloc_chunk(
                id,
                parent_chunk,
                &mut self.node_to_chunk,
                &mut self.chunks,
                &mut self.free_chunks,
                &mut self.props,
                &mut self.arenas,
            );
            if id == NodeId::ROOT {
                root_chunk = cidx;
            }

            if cidx.index() >= self.live_epoch_marks.len() {
                self.live_epoch_marks.resize(cidx.index() + 1, 0);
            }
            self.live_epoch_marks[cidx.index()] = cur_epoch;

            let mut meta = self.chunks[cidx.index()];
            let was_live = meta.is_live();
            meta.flags |= CHUNK_LIVE;
            meta.set_pos_display(
                style_src.position_of(env.store, id),
                style_src.display_of(env.store, id),
            );

            let prev_tf = self.props.transforms[cidx.index()];
            let prev_hidden = self.props.effects[cidx.index()].effective_hidden;

            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);

            let mut tf_node = prev_tf;
            let mut clip_node = self.props.clips[cidx.index()];
            let mut effect_node = self.props.effects[cidx.index()];
            env.fill_property_nodes(
                id,
                base_rect,
                inherited_hidden,
                &style,
                &mut tf_node,
                &mut clip_node,
                &mut effect_node,
                &mut self.props.scrolls,
            );
            let prev_size_eq = was_live
                && prev_tf.width.to_bits() == tf_node.width.to_bits()
                && prev_tf.height.to_bits() == tf_node.height.to_bits();
            if tf_node.is_sticky() {
                self.props.sticky_chunks.push((id, cidx));
            }
            if tf_node.is_top_layer() {
                self.props.top_layer_chunks.push(cidx);
            }
            self.props.transforms[cidx.index()] = tf_node;
            self.props.clips[cidx.index()] = clip_node;
            self.props.effects[cidx.index()] = effect_node;

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_tree,
                env.frame_hooks,
                id,
                &style,
                parent_text,
            );
            let new_inherit_hash =
                compute_inherit_hash(resolved_text, effect_node.effective_hidden);
            let cur_plugin_epoch = env.plugin_epoch_of(id);
            let was_touched = self
                .touched_epoch_marks
                .get(id.index())
                .copied()
                .unwrap_or(0)
                == cur_touched;

            let node_needs_emit = force_reemit_all
                || is_new
                || !was_live
                || !prev_size_eq
                || prev_hidden != effect_node.effective_hidden
                || meta.child_inherit_hash != new_inherit_hash
                || meta.plugin_epoch != cur_plugin_epoch
                || env.focus.focused_node == Some(id)
                || env.store.has::<TextInput>(id)
                || (changes.is_empty() && !include_dirty_scratch)
                || was_touched;

            meta.resolved_text = resolved_text;
            meta.child_inherit_hash = new_inherit_hash;

            if node_needs_emit {
                env.emit_chunk_local_ops(
                    id,
                    tf_node.width,
                    tf_node.height,
                    &style,
                    resolved_text,
                    effect_node.effective_hidden,
                    &mut self.arenas,
                    &mut meta,
                );
                self.stats.chunks_emitted += 1;
                if let Some(heat) = inspector_heat.as_deref_mut() {
                    heat.record_paint_reemit(id, SceneDirtyKind::LayoutOrTree);
                }
            }
            self.chunks[cidx.index()] = meta;

            if !env.store.is_inline_context_root(id) {
                for &child_id in env.store.children(id).iter().rev() {
                    self.walk_scratch.push((
                        child_id,
                        cidx,
                        effect_node.effective_hidden,
                        Some(resolved_text),
                    ));
                }
            }
        }

        for idx in 0..self.chunks.len() {
            let visited = self.live_epoch_marks.get(idx).copied().unwrap_or(0) == cur_epoch;
            if !visited && self.chunks[idx].is_live() {
                let mut meta = self.chunks[idx];
                self.arenas.retire_chunk_ops(&mut meta);
                meta.flags &= !(CHUNK_LIVE | CHUNK_IS_REAL_SC);
                let nid = meta.node_id;
                if nid.index() < self.node_to_chunk.len()
                    && self.node_to_chunk[nid.index()] == ChunkIdx(idx as u32)
                {
                    self.node_to_chunk[nid.index()] = ChunkIdx::NONE;
                }
                self.chunks[idx] = meta;
                self.free_chunks.push(ChunkIdx(idx as u32));
            }
        }

        self.rebuild_stacking_plan(env);
        self.arenas.maybe_compact(&mut self.chunks);
        self.root = root_chunk.is_some().then_some(root_chunk);
        self.initialized = true;
    }
}
