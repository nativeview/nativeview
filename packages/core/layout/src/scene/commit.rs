//! The single commit pipeline of a [`LaidOutScene`]: every backend and runtime applies a
//! committed `ChangeSet` through [`LaidOutScene::commit_frame`] /
//! [`LaidOutScene::commit_frame_with`], so sync → layout → scroll → overlays → focus (→ scroll,
//! overlays again after a focus-driven re-layout) runs in exactly one order everywhere.

use nativeview_engine::FocusRecoveryResult;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    DebugId, Interaction, Responsive, Scroll, Transform as TransformTable,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;

use super::{LaidOutScene, cascade_of};

/// Accumulates concentric corner changes across between-commit interaction passes
/// (`sync_interaction_dirty`), multi-pass `commit_frame` runs (overlay fallback / focus recovery),
/// and multi-pass publish loops with zero steady-state allocations.
#[derive(Default)]
pub(crate) struct ConcentricDirtyState {
    between_commits: Vec<NodeId>,
    between_marks: Vec<u32>,
    between_epoch: u32,
    commit_changed: Vec<NodeId>,
    commit_marks: Vec<u32>,
    commit_epoch: u32,
    pending_publish: Vec<NodeId>,
    pending_marks: Vec<u32>,
    pending_epoch: u32,
    in_commit: bool,
}

#[inline]
fn push_dedup(list: &mut Vec<NodeId>, marks: &mut Vec<u32>, epoch: &mut u32, ids: &[NodeId]) {
    if ids.is_empty() {
        return;
    }
    if *epoch == 0 {
        *epoch = 1;
    }
    let ep = *epoch;
    for &id in ids {
        let idx = id.index();
        if idx >= marks.len() {
            marks.resize(idx + 1, 0);
        }
        if marks[idx] != ep {
            marks[idx] = ep;
            list.push(id);
        }
    }
}

#[inline]
fn clear_dedup(list: &mut Vec<NodeId>, marks: &mut Vec<u32>, epoch: &mut u32) {
    list.clear();
    *epoch = epoch.wrapping_add(1).max(1);
    if *epoch == 1 {
        marks.fill(0);
    }
}

impl ConcentricDirtyState {
    #[inline]
    pub(crate) fn begin_commit(&mut self) {
        self.in_commit = true;
        clear_dedup(&mut self.commit_changed, &mut self.commit_marks, &mut self.commit_epoch);
        if !self.between_commits.is_empty() {
            core::mem::swap(&mut self.commit_changed, &mut self.between_commits);
            core::mem::swap(&mut self.commit_marks, &mut self.between_marks);
            core::mem::swap(&mut self.commit_epoch, &mut self.between_epoch);
            clear_dedup(
                &mut self.between_commits,
                &mut self.between_marks,
                &mut self.between_epoch,
            );
        }
    }

    #[inline]
    pub(crate) fn record_after_layout(&mut self, changed: &[NodeId]) {
        if changed.is_empty() {
            return;
        }
        push_dedup(
            &mut self.pending_publish,
            &mut self.pending_marks,
            &mut self.pending_epoch,
            changed,
        );
        if self.in_commit {
            push_dedup(
                &mut self.commit_changed,
                &mut self.commit_marks,
                &mut self.commit_epoch,
                changed,
            );
        } else {
            push_dedup(
                &mut self.between_commits,
                &mut self.between_marks,
                &mut self.between_epoch,
                changed,
            );
        }
    }

    #[inline]
    pub(crate) fn end_commit(&mut self) {
        self.in_commit = false;
    }

    #[inline]
    pub(crate) fn changed_concentric(&self) -> &[NodeId] {
        if !self.between_commits.is_empty() {
            &self.between_commits
        } else {
            &self.commit_changed
        }
    }

    #[inline]
    pub(crate) fn pending_publish(&self) -> &[NodeId] {
        &self.pending_publish
    }

    #[inline]
    pub(crate) fn clear_pending_publish(&mut self) {
        clear_dedup(
            &mut self.pending_publish,
            &mut self.pending_marks,
            &mut self.pending_epoch,
        );
        clear_dedup(
            &mut self.between_commits,
            &mut self.between_marks,
            &mut self.between_epoch,
        );
    }

    pub(crate) fn reset(&mut self) {
        self.between_commits.clear();
        self.between_marks.clear();
        self.between_epoch = 0;
        self.commit_changed.clear();
        self.commit_marks.clear();
        self.commit_epoch = 0;
        self.pending_publish.clear();
        self.pending_marks.clear();
        self.pending_epoch = 0;
        self.in_commit = false;
    }
}

/// Backend extensions threaded through [`LaidOutScene::commit_frame_with`].
pub trait CommitHooks<L: StoreLayoutEngine> {
    /// Runs once layout and scroll offsets are current, before overlays are reconciled. Returns
    /// `true` when overlay geometry must be re-resolved even if layout and scroll did not move
    /// (e.g. a frame hook now animates an anchor's transform).
    fn after_layout(
        &mut self,
        _scene: &LaidOutScene<L>,
        _store: &NodeStore,
        _changes: &ChangeSet,
    ) -> bool {
        false
    }

    /// Effective (e.g. animated) transform of `id`, given its committed `base`, used to place
    /// anchored overlays.
    fn resolve_transform(&self, _id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        base
    }
}

/// [`CommitHooks`] that add nothing (store-only backends, the runtime).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCommitHooks;

impl<L: StoreLayoutEngine> CommitHooks<L> for NoCommitHooks {}

/// What one [`LaidOutScene::commit_frame`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitOutcome {
    /// A layout pass ran (rects may have changed), including a focus-driven re-layout.
    pub layout_ran: bool,
    /// `true` when `layout_ran` came solely from scroll-triggered in-tree anchor updates (no
    /// layout pass, fallback relayout, focus relayout, or anchor/transform table mutation ran).
    pub scroll_only_anchor_update: bool,
    /// Deterministic focus recovery applied after overlays were reconciled.
    pub focus: FocusRecoveryResult,
    /// Focus recovery changed `StateRules` / paragraphs and re-ran layout.
    pub focus_layout_ran: bool,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Updates the host display corner radii used as the root concentric radius seed.
    #[inline]
    pub fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) -> bool {
        self.layout.set_display_corners(corners)
    }

    /// Returns the currently configured host display corner radii.
    #[inline]
    pub fn display_corners(&self) -> nativeview_abi::DisplayCornerRadii {
        self.layout.display_corners()
    }

    /// Returns the latest resolved concentric [`nativeview_tables::shape::RectShape`] for `id`.
    #[inline]
    pub fn resolved_concentric(&self, id: NodeId) -> Option<nativeview_tables::shape::RectShape> {
        self.layout.resolved_concentric(id)
    }

    /// Exact set of nodes whose resolved concentric shape changed during the latest commit (or
    /// between-commit interaction pass).
    #[inline]
    pub fn changed_concentric(&self) -> &[NodeId] {
        self.pending_concentric.changed_concentric()
    }

    /// Accumulated concentric dirty `NodeId`s awaiting publish consumption.
    #[inline]
    pub fn pending_concentric_dirty(&self) -> &[NodeId] {
        self.pending_concentric.pending_publish()
    }

    /// Clears the publish-consumed concentric dirty buffer alongside
    /// [`Self::clear_pending_interaction_dirty`].
    #[inline]
    pub fn clear_pending_concentric_dirty(&mut self) {
        self.pending_concentric.clear_pending_publish();
    }

    /// Monotonic epoch bumped whenever any resolved concentric shape changes.
    #[inline]
    pub fn concentric_epoch(&self) -> u64 {
        self.layout.concentric_epoch()
    }

    /// Syncs interaction removals/disabled state, scroll removals, and layout changes without
    /// running the layout pass yet.
    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.layout_commit_epoch = self.layout_commit_epoch.wrapping_add(1).max(1);
        for &id in &changes.removed {
            let _ = self.interaction.remove_node_slice(id);
            self.scroll.remove(id);
            self.scroll_physics.cancel_node(id);
            self.bump_interaction_epoch();
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.scroll.remove(id);
                self.scroll_physics.cancel_node(id);
            }
            for &id in &tc.nodes {
                let enabled = store.is_live(id)
                    && store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.maintain_visible_content_position());
                self.scroll.sync_maintain_node(id, enabled);
            }
        }
        for &id in changes.created.iter().chain(&changes.touched) {
            if !store.is_live(id) {
                continue;
            }
            let disabled = store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.disabled());
            if self.interaction.is_disabled(id) != disabled {
                let _ = self.interaction.set_disabled_slice(id, disabled);
                self.bump_interaction_epoch();
            }
        }
        if self.prune_disconnected_in_store(store) {
            self.bump_interaction_epoch();
        }
        if self.prune_invalid_captures(store) {
            self.bump_interaction_epoch();
        }
        self.sync_a11y_state_epoch(store, changes);
        self.sync_layout_listeners(store, changes);
        self.layout
            .sync_changes_with_interaction(store, changes, Some(&self.interaction));
        let cascade = cascade_of(&self.layout, &self.interaction);
        self.scroll_bounds_cache.get_mut().sync_changes(
            store,
            changes,
            self.layout.responsive_epoch(),
            |id| cascade.display(store, id),
        );
    }

    /// Runs the engine's self-gated layout pass for the store root at the current viewport
    /// (state-rule re-layouts between commits; commits go through [`Self::commit_frame`]).
    pub fn recompute_layout(&mut self, store: &NodeStore) -> bool {
        self.layout_commit_epoch = self.layout_commit_epoch.wrapping_add(1).max(1);
        self.commit_changed_override = None;
        self.capture_scroll_anchors(store);
        let ran = self.layout.compute_layout_with_interaction(
            store,
            NodeId::ROOT,
            self.viewport,
            Some(&self.interaction),
        );
        self.pending_concentric
            .record_after_layout(self.layout.changed_concentric());
        if ran {
            self.layout_epoch = self.layout_epoch.wrapping_add(1);
        }
        self.apply_text_overflow(store, ran);
        let changed_rects = self.layout.changed_rects();
        let resp_epoch = self.layout.responsive_epoch();
        let cascade = cascade_of(&self.layout, &self.interaction);
        self.scroll_bounds_cache.get_mut().after_layout(
            store,
            ran,
            changed_rects,
            resp_epoch,
            |id| cascade.display(store, id),
        );
        if !ran && self.scroll.last_top_spacers.is_empty() {
            self.scroll.captured_anchors.clear();
        }
        self.last_layout_ran = ran;
        ran
    }

    /// Applies one committed `ChangeSet` (empty on clean ticks): the only commit entry point.
    #[inline]
    pub fn commit_frame(&mut self, store: &NodeStore, changes: &ChangeSet) -> CommitOutcome {
        self.commit_frame_with(store, changes, &mut NoCommitHooks)
    }

    /// [`Self::commit_frame`] with backend `hooks` (animated transforms, frame hooks).
    pub fn commit_frame_with<H: CommitHooks<L>>(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        hooks: &mut H,
    ) -> CommitOutcome {
        self.commit_changed_override = None;
        self.pending_concentric.begin_commit();
        self.sync_changes(store, changes);
        let ran = self.recompute_layout(store);
        let _ = self.reconcile_scroll_offsets_if_needed(store, changes, ran);
        let hooks_dirty = hooks.after_layout(self, store, changes);
        // Offsets moved by layout clamping above or by wheel / physics input since the last
        // reconcile: anchored overlays and in-tree anchors follow them here, once.
        let scrolled = self.scroll.take_moved();
        let non_scroll_anchor_trigger = ran
            || hooks_dirty
            || changes.table(TransformTable::slot()).is_some()
            || changes.table(Responsive::slot()).is_some()
            || changes.table(DebugId::slot()).is_some();
        let mut in_tree_anchors_ran = false;
        if self.layout.has_in_tree_anchors() && (non_scroll_anchor_trigger || scrolled) {
            self.reconcile_in_tree_anchors_with_transform(store, |id, b| {
                hooks.resolve_transform(id, b)
            });
            in_tree_anchors_ran = true;
        }
        self.reconcile_overlays_if_needed(
            store,
            changes,
            ran || scrolled || hooks_dirty,
            |id, b| hooks.resolve_transform(id, b),
        );
        let mut fallback_layout_ran = false;
        if self.overlays.take_fallback_needs_relayout() {
            fallback_layout_ran = self.recompute_layout(store);
            if fallback_layout_ran {
                self.reconcile_overlays_with_transform(store, |id, b| hooks.resolve_transform(id, b));
                let _ = self.overlays.take_fallback_needs_relayout();
            }
        }
        let (focus, focus_layout_ran) =
            self.reconcile_focus_after_commit(store, changes, ran || fallback_layout_ran);
        if focus_layout_ran {
            // `last_reconciled_scroll_nodes` reports this commit's union of both scroll passes.
            let scroll = &mut self.scroll;
            scroll.commit_changed.clear();
            scroll
                .commit_changed
                .extend_from_slice(&scroll.changed_scratch);
            let _ = self.reconcile_scroll_offsets_if_needed(store, changes, true);
            let scroll = &mut self.scroll;
            for &id in &scroll.commit_changed {
                if !scroll.changed_scratch.contains(&id) {
                    scroll.changed_scratch.push(id);
                }
            }
            self.reconcile_overlays_if_needed(store, changes, true, |id, b| {
                hooks.resolve_transform(id, b)
            });
            let _ = self.overlays.take_fallback_needs_relayout();
        } else if self.scroll.take_moved() {
            if self.layout.has_in_tree_anchors() {
                self.reconcile_in_tree_anchors_with_transform(store, |id, b| {
                    hooks.resolve_transform(id, b)
                });
            }
            self.reconcile_overlays_if_needed(store, changes, true, |id, b| {
                hooks.resolve_transform(id, b)
            });
            let _ = self.overlays.take_fallback_needs_relayout();
        }
        self.focus_policy.on_scene_commit(store);
        self.pending_concentric.end_commit();
        let layout_ran = ran || in_tree_anchors_ran || fallback_layout_ran || focus_layout_ran;
        let scroll_only_anchor_update = in_tree_anchors_ran
            && scrolled
            && !non_scroll_anchor_trigger
            && !fallback_layout_ran
            && !focus_layout_ran;
        CommitOutcome {
            layout_ran,
            scroll_only_anchor_update,
            focus,
            focus_layout_ran,
        }
    }
}
