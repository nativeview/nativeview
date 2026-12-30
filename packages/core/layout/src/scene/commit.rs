//! The single commit pipeline of a [`LaidOutScene`]: every backend and runtime applies a
//! committed `ChangeSet` through [`LaidOutScene::commit_frame`] /
//! [`LaidOutScene::commit_frame_with`], so sync → layout → scroll → overlays → focus (→ scroll,
//! overlays again after a focus-driven re-layout) runs in exactly one order everywhere.

use nativeview_engine::FocusRecoveryResult;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    DebugId, Interaction, Overlay, Responsive, Scroll, Transform as TransformTable,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;

use super::{LaidOutScene, cascade_of};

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
    /// `true` when `layout_ran` came solely from scroll-triggered updates of in-tree anchors and of
    /// overlays that have more or less room (no layout pass, fallback relayout, focus relayout, or
    /// anchor/transform table mutation ran).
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
        self.concentric_changes.latest()
    }

    /// The nodes whose resolved concentric shape changed since [`Self::mark_published`].
    #[inline]
    pub fn unpublished_concentric(&self) -> &[NodeId] {
        self.concentric_changes.unpublished()
    }

    /// The paragraphs that a pointer or the focus has changed since the latest commit. If there are none, those that look
    /// different since that commit.
    #[inline]
    pub fn changed_paragraphs(&self) -> &[NodeId] {
        self.paragraph_changes.latest()
    }

    /// The paragraphs that look different since [`Self::mark_published`].
    #[inline]
    pub fn unpublished_paragraphs(&self) -> &[NodeId] {
        self.paragraph_changes.unpublished()
    }

    /// The epochs of [`Self::changed_concentric`] and of [`Self::changed_paragraphs`]. Who has taken those over does not have to
    /// do it again until there is another epoch.
    #[inline]
    pub fn changed_epochs(&self) -> [u64; 2] {
        [self.concentric_changes.epoch(), self.paragraph_changes.epoch()]
    }

    /// Everything that has changed so far is in a published frame.
    pub fn mark_published(&mut self) {
        self.interaction_epochs.clear_pending_dirty();
        self.concentric_changes.publish();
        self.paragraph_changes.publish();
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
        self.concentric_changes.record(self.layout.changed_concentric());
        if ran {
            self.layout_epoch = self.layout_epoch.wrapping_add(1);
        }
        self.after_boxes_changed(store, ran);
        if !ran && self.scroll.last_top_spacers.is_empty() {
            self.scroll.captured_anchors.clear();
        }
        self.last_layout_ran = ran;
        ran
    }

    /// Cuts the texts again that are too long for their boxes, records those that look different, and forgets how far
    /// containers with new boxes scroll.
    pub(super) fn after_boxes_changed(&mut self, store: &NodeStore, ran: bool) {
        self.apply_text_overflow(store, ran);
        if let Some(paragraphs) = self.layout.paragraphs() {
            self.paragraph_changes.record(paragraphs.dirty_layout_paragraphs());
            self.paragraph_changes.record(paragraphs.dirty_paint_paragraphs());
        }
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
    }

    /// Clamps the scroll offsets once more after boxes have changed again. [`Self::last_reconciled_scroll_nodes`] keeps the
    /// nodes of the time before.
    pub(super) fn reconcile_scroll_offsets_again(&mut self, store: &NodeStore) {
        let mut before = core::mem::take(&mut self.scroll.commit_changed);
        before.clear();
        before.extend_from_slice(&self.scroll.changed_scratch);
        let _ = self.reconcile_scroll_offsets(store);
        for &id in &before {
            if !self.scroll.changed_scratch.contains(&id) {
                self.scroll.changed_scratch.push(id);
            }
        }
        self.scroll.commit_changed = before;
    }

    /// Joins the changed rects of the engine with those of the passes before in this commit, which it forgets with every
    /// pass. Returns what [`Self::changed_rects`] is from then on.
    pub(super) fn join_changed_rects(&mut self) -> Option<bool> {
        if self.commit_changed_override.is_none() {
            self.commit_changed_rects.clear();
        }
        let is_exact = self.commit_changed_override != Some(false)
            && self.layout.changed_rects().map(|changed| self.commit_changed_rects.extend(changed)).is_some();
        self.commit_changed_override = Some(is_exact);
        self.commit_changed_override
    }

    /// Another layout pass in the same commit.
    fn recompute_layout_again(&mut self, store: &NodeStore) -> bool {
        let before = self.join_changed_rects();
        let ran = self.recompute_layout(store);
        self.commit_changed_override = before;
        self.join_changed_rects();
        self.last_layout_ran = true;
        ran
    }

    /// Forgets the changed rects and scroll offsets of the last commit. A backend that has synced them calls this before it
    /// follows a scroll or an animation between two commits, so that they are what those have changed.
    pub fn clear_changed_rects(&mut self) {
        self.commit_changed_override = None;
        self.layout.clear_changed_rects();
        self.scroll.changed_scratch.clear();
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
        self.concentric_changes.begin_commit();
        self.paragraph_changes.begin_commit();
        self.sync_changes(store, changes);
        let ran = self.recompute_layout(store);
        let mut overlays_ran = ran && self.fit_opened_overlays(store, |id, b| hooks.resolve_transform(id, b));
        let _ = self.reconcile_scroll_offsets_if_needed(store, changes, ran);
        let hooks_dirty = hooks.after_layout(self, store, changes);
        // Offsets moved by layout clamping above or by wheel / physics input since the last
        // reconcile: anchored overlays and in-tree anchors follow them here, once.
        let mut scrolled = self.scroll.take_moved();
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
        overlays_ran |= self.reconcile_overlays_if_needed(
            store,
            changes,
            ran || scrolled || hooks_dirty,
            |id, b| hooks.resolve_transform(id, b),
        );
        let mut second_layout_ran = false;
        if self.overlays.take_needs_layout() {
            second_layout_ran = self.recompute_layout_again(store);
            if second_layout_ran {
                self.reconcile_scroll_offsets_again(store);
                let _ = self.follow_anchors(store, |id, b| hooks.resolve_transform(id, b));
                let _ = self.overlays.take_needs_layout();
            }
        }
        let has_new_rects = ran || in_tree_anchors_ran || overlays_ran || second_layout_ran;
        let (focus, focus_layout_ran) = self.reconcile_focus_after_commit(store, changes, has_new_rects);
        if focus_layout_ran {
            self.reconcile_scroll_offsets_again(store);
            let _ = self.follow_anchors(store, |id, b| hooks.resolve_transform(id, b));
            let _ = self.overlays.take_needs_layout();
        } else if self.scroll.take_moved() {
            scrolled = true;
            in_tree_anchors_ran |= self.layout.has_in_tree_anchors();
            overlays_ran |= self.follow_anchors(store, |id, b| hooks.resolve_transform(id, b));
            let _ = self.overlays.take_needs_layout();
        }
        if self.commit_changed_override.is_some() {
            self.join_changed_rects();
        }
        self.focus_policy.on_scene_commit(store);
        self.concentric_changes.end_commit();
        self.paragraph_changes.end_commit();
        let layout_ran = has_new_rects || in_tree_anchors_ran || overlays_ran || focus_layout_ran;
        let has_other_overlays = overlays_ran && changes.table(Overlay::slot()).is_some();
        let scroll_only_anchor_update = layout_ran
            && scrolled
            && !non_scroll_anchor_trigger
            && !has_other_overlays
            && !second_layout_ran
            && !focus_layout_ran;
        CommitOutcome {
            layout_ran,
            scroll_only_anchor_update,
            focus,
            focus_layout_ran,
        }
    }
}
