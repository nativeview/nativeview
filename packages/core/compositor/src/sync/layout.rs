//! O(changed) subtree-scoped incremental `LAYOUT` delta sync for [`super::CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_layout::{InspectorHeatTracker, LaidOutScene, StackingNodeRole, StoreLayoutEngine};
use nativeview_store::ChangeSet;
use nativeview_engine::semantics::is_subtree_closed_overlay;

use super::CompositorStackingStyleSource;
use crate::chunks::NodeChunkMeta;
use crate::damage::DamageRegion;
use crate::emit::SceneSyncEnv;
use crate::hooks::{
    is_node_display_contents_effective, is_subtree_display_none_effective, CompositorFrameHooks,
    CompositorPlugins,
};
use crate::paragraph_arena::lift_inline_to_paragraph;
use crate::property_tree::TF_SHOW_SCROLLBARS;
use crate::{CompositorScene, SceneDirtyKind};

impl CompositorScene {
    /// The nodes with other corners, unless this scene has taken them over already.
    pub(crate) fn take_corners<'a, L: StoreLayoutEngine>(&mut self, scene: &'a LaidOutScene<L>) -> &'a [NodeId] {
        let [epoch, _] = scene.changed_epochs();
        let is_known = core::mem::replace(&mut self.synced_changes[0], epoch) == epoch;
        if is_known { &[] } else { scene.changed_concentric() }
    }

    /// The paragraphs that look different, unless this scene has taken them over already.
    pub(crate) fn take_paragraphs<'a, L: StoreLayoutEngine>(&mut self, scene: &'a LaidOutScene<L>) -> &'a [NodeId] {
        let [_, epoch] = scene.changed_epochs();
        let is_known = core::mem::replace(&mut self.synced_changes[1], epoch) == epoch;
        if is_known { &[] } else { scene.changed_paragraphs() }
    }

    fn queue_touched_and_paragraphs<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        touched: impl IntoIterator<Item = NodeId>,
    ) -> u64 {
        self.begin_dirty_queue();
        self.touched_epoch = self.touched_epoch.wrapping_add(1).max(1);
        let cur_touched = self.touched_epoch;
        let mark = |this: &mut Self, id: NodeId| {
            let idx = id.index();
            if idx >= this.touched_epoch_marks.len() {
                this.touched_epoch_marks.resize(idx + 1, 0);
            }
            this.touched_epoch_marks[idx] = cur_touched;
            this.enqueue_dirty(id);
        };
        for id in touched {
            if env.store.is_connected(id)
                && let Some(target) = lift_inline_to_paragraph(env, id)
            {
                mark(self, target);
            }
        }
        let (corners, paragraphs) = (self.take_corners(env.layout_scene), self.take_paragraphs(env.layout_scene));
        for &id in corners.iter().chain(paragraphs) {
            if env.store.is_connected(id) {
                mark(self, id);
            }
        }
        cur_touched
    }

    /// Synchronizes an interaction-driven (`:hover`/`:focus`) relayout via the O(changed) fast
    /// path when structural roles stay invariant, falling back to `sync_full_tree` without
    /// clearing `ChunkArenas` otherwise.
    pub fn sync_layout_delta<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        dirty_nodes: &[NodeId],
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
    ) {
        let mut damage = DamageRegion::empty();
        let resp_changed =
            env.layout_scene.responsive_epoch() != self.last_responsive_epoch;
        if resp_changed || !self.initialized {
            damage.mark_full(self.viewport_rect());
        }
        let cur_touched = self.queue_touched_and_paragraphs(env, dirty_nodes.iter().copied());
        let style_dirty_len = self.dirty_nodes_scratch.len();
        if self.initialized
            && !resp_changed
            && self.try_sync_layout_delta_queued(
                env,
                cur_touched,
                style_dirty_len,
                inspector_heat.as_deref_mut(),
                &mut damage,
            )
        {
            self.push_damage(damage);
            return;
        }
        self.dirty_nodes_scratch.truncate(style_dirty_len);
        self.stats.last_dirty_kind = Some(SceneDirtyKind::LayoutOrTree);
        self.stats.layout_tree_syncs += 1;
        self.sync_full_tree(
            env,
            &ChangeSet::default(),
            &[],
            resp_changed,
            true,
            inspector_heat,
            &mut damage,
        );
        self.push_damage(damage);
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
    }

    /// Attempts O(changed) incremental layout sync for a `LayoutOrTree` commit without tree
    /// structure or resource changes.
    pub(crate) fn try_sync_layout_delta_commit<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[NodeId],
        inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) -> bool {
        if env.layout_scene.responsive_epoch() != self.last_responsive_epoch {
            return false;
        }
        let touched = changes
            .touched
            .iter()
            .copied()
            .chain(plugin_dirty_nodes.iter().copied());
        let cur_touched = self.queue_touched_and_paragraphs(env, touched);
        let style_dirty_len = self.dirty_nodes_scratch.len();
        self.try_sync_layout_delta_queued(env, cur_touched, style_dirty_len, inspector_heat, damage)
    }

    fn try_sync_layout_delta_queued<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        cur_touched: u64,
        style_dirty_len: usize,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) -> bool {
        let para_flip = env.layout_scene.paragraphs().is_some_and(|p| {
            !p.inline_to_box_transitions().is_empty() || !p.box_to_inline_transitions().is_empty()
        });
        let Some(changed_rects) = env.layout_scene.changed_rects() else {
            return false;
        };
        if self.root.is_none()
            || env.layout_scene.top_layer().generation() != self.last_top_layer_gen
            || para_flip
        {
            return false;
        }
        for &id in changed_rects {
            if env.store.is_connected(id) && !env.store.is_inline(id) {
                self.enqueue_dirty(id);
            }
        }
        let initial_len = self.dirty_nodes_scratch.len();
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        for i in 0..initial_len {
            let id = self.dirty_nodes_scratch[i];
            if !env.store.is_connected(id) { continue; }
            let Some(cidx) = self.live_chunk_idx(id) else {
                let absent = is_subtree_display_none_effective(env.store, env.layout_scene, id)
                    || is_subtree_closed_overlay(env.store, id)
                    || env.layout_scene.layout_of(id).is_none();
                if absent && !is_node_display_contents_effective(env.store, env.layout_scene, id) {
                    continue;
                }
                return false;
            };
            if env.layout_scene.layout_of(id).is_none() {
                return false;
            }
            if i >= style_dirty_len {
                continue;
            }
            let is_top_layer = env.is_top_layer_root(id);
            let meta = self.chunks[cidx.index()];
            let tf = self.props.transforms[cidx.index()];
            let clip = self.props.clips[cidx.index()];
            let eff = self.props.effects[cidx.index()];
            let (parent_hidden, _, _, _) = self.resolve_parent_inheritance(env, id, meta.parent_chunk);
            let role =
                StackingNodeRole::resolve(env.store, &style_src, id, is_top_layer, parent_hidden);
            if role.absent
                || is_top_layer != tf.is_top_layer()
                || meta.pos_display_bits()
                    != NodeChunkMeta::encode_pos_display(role.position, role.display)
                || meta.is_real_sc() != role.is_real_sc
                || meta.has_text_split() != role.has_text_split
                || tf.has_transform() != role.has_transform
                || (role.is_real_sc && self.stacking.sc_item_z_changed(id, role.sc_z))
                || role.clips_children != clip.clips_children
                || role.has_clip_path != self.props.clip_path(clip.clip_path_idx).is_some()
                || (role.clips_children
                    && role.has_border_shape
                        != self.props.border_shape(clip.clip_path_idx).is_some())
                || role.is_scrollable != tf.scroll_idx.is_some()
                || role.shows_scrollbars != ((tf.flags & TF_SHOW_SCROLLBARS) != 0)
                || role.effective_hidden != eff.effective_hidden
            {
                return false;
            }
        }
        self.reemit_dirty_nodes(
            env,
            Some((cur_touched, initial_len)),
            inspector_heat.as_deref_mut(),
            damage,
        );
        self.refresh_affected_scroll_containers(env, initial_len, damage);
        self.refresh_scope_bands_for_dirty(env.store, initial_len);
        self.refresh_sticky_chunks(env, damage);
        if !self.props.top_layer_chunks.is_empty() {
            let _ = self.refresh_top_layer_overlays(env, inspector_heat, damage);
        }
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind = Some(SceneDirtyKind::LayoutOrTree);
        self.stats.layout_incremental_paths += 1;
        true
    }

    fn refresh_affected_scroll_containers<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        initial_len: usize,
        damage: &mut DamageRegion,
    ) {
        if self.props.scrolls.is_empty() {
            return;
        }
        self.live_epoch = self.live_epoch.wrapping_add(1).max(1);
        let mark_epoch = self.live_epoch;
        let reconciled = env.layout_scene.last_reconciled_scroll_nodes();
        for i in 0..initial_len + reconciled.len() {
            let start = if i < initial_len {
                self.dirty_nodes_scratch[i]
            } else {
                reconciled[i - initial_len]
            };
            let mut cur = Some(start);
            while let Some(nid) = cur {
                let nidx = nid.index();
                if nidx >= self.live_epoch_marks.len() {
                    self.live_epoch_marks.resize(nidx + 1, 0);
                }
                if self.live_epoch_marks[nidx] == mark_epoch {
                    break;
                }
                self.live_epoch_marks[nidx] = mark_epoch;
                if let Some(cidx) = self.live_chunk_idx(nid) {
                    let tf = self.props.transforms[cidx.index()];
                    if tf.scroll_idx.is_some() {
                        let next = env.build_scroll_property_node(nid, tf.width, tf.height);
                        let changed = self
                            .props
                            .scrolls
                            .get_mut(tf.scroll_idx.index())
                            .is_some_and(|sc| {
                                let prev = *sc;
                                *sc = next;
                                prev.content_w.to_bits() != next.content_w.to_bits()
                                    || prev.content_h.to_bits() != next.content_h.to_bits()
                                    || prev.scroll_shift_x.to_bits() != next.scroll_shift_x.to_bits()
                                    || prev.scroll_shift_y.to_bits() != next.scroll_shift_y.to_bits()
                                    || prev.scroll_raw_x.to_bits() != next.scroll_raw_x.to_bits()
                                    || prev.scroll_raw_y.to_bits() != next.scroll_raw_y.to_bits()
                                    || prev.overscroll_x.to_bits() != next.overscroll_x.to_bits()
                                    || prev.overscroll_y.to_bits() != next.overscroll_y.to_bits()
                                    || prev.fading_edge_length.to_bits()
                                        != next.fading_edge_length.to_bits()
                            });
                        if changed {
                            self.record_scroll_container_damage(cidx, damage);
                        }
                    }
                }
                cur = env.store.parent(nid).filter(|&p| p != nid);
            }
        }
    }

    pub(super) fn enqueue_dirty_with_divide_children(
        &mut self,
        store: &nativeview_store::NodeStore,
        target: NodeId,
    ) {
        self.enqueue_dirty(target);
        let has_divide = |nid: NodeId| {
            store
                .try_row::<nativeview_tables::tables::Responsive>(nid)
                .and_then(|r| {
                    store.resource::<nativeview_tables::rules::StyleRules>(r.style_rules())
                })
                .is_some_and(|sr| {
                    sr.summary_mask()
                        .contains(nativeview_tables::rules::RuleSummaryMask::HAS_CHILD_DIVIDE)
                })
        };
        if has_divide(target) {
            for &child in store.children(target) {
                if store.is_connected(child) {
                    self.enqueue_dirty(child);
                }
            }
        }
        if let Some(parent) = store.parent(target).filter(|&p| p != target)
            && has_divide(parent)
        {
            for &sib in store.children(parent) {
                if store.is_connected(sib) {
                    self.enqueue_dirty(sib);
                }
            }
        }
    }
}

/// Whether `next` differs from the filter chains `eff` currently holds.
#[inline]
pub(super) fn self_filters_differ(
    props: &crate::property_tree::PropertyTrees,
    eff: &crate::property_tree::EffectNode,
    next: &crate::property_tree::FilterSlot,
) -> bool {
    props.filters(eff).map_or(!next.is_empty(), |cur| cur != next)
}

/// Whether `next` differs from the `mask-image` `eff` currently holds.
#[inline]
pub(super) fn self_masks_differ(
    props: &crate::property_tree::PropertyTrees,
    eff: &crate::property_tree::EffectNode,
    next: Option<&nativeview_tables::tables::MaskImage>,
) -> bool {
    props.mask_image(eff) != next
}
