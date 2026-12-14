//! Post-commit deterministic focus recovery and `:focus-visible` reconciliation on [`LaidOutScene`].

use nativeview_engine::{FocusRecoveryResult, is_text_entry_node, resolve_focus_recovery};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::FocusModality;
use crate::StoreLayoutEngine;

use super::style_cascade::state_rules_touch_layout;
use super::{LaidOutScene, cascade_of};

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Records the most recent user-initiated input modality (`Pointer` or `Keyboard`),
    /// driving `:focus-visible` for subsequent programmatic focus transitions.
    #[inline]
    pub fn record_input_modality(&mut self, modality: FocusModality) {
        self.interaction.record_input_modality(modality);
    }

    /// Drains the focus transition produced by the most recent post-commit focus reconciliation:
    /// `(previous_focused, next_focused, focus_visible)`.
    #[inline]
    pub fn take_focus_transition(&mut self) -> Option<(Option<NodeId>, Option<NodeId>, bool)> {
        self.last_focus_transition.take()
    }

    /// Snapshots Pass 1's `changed_rects()` before post-commit focus recovery can overwrite or
    /// clear the layout engine's per-pass buffer. Returns `true` if Pass 1 required a full scan.
    fn snapshot_pass1_changed_rects(&mut self) -> bool {
        self.commit_changed_rects.clear();
        let Some(pass1) = self.layout.changed_rects() else {
            return true;
        };
        self.commit_changed_epoch = self.commit_changed_epoch.wrapping_add(1);
        if self.commit_changed_epoch == 0 {
            self.commit_changed_marks.fill(0);
            self.commit_changed_epoch = 1;
        }
        let epoch = self.commit_changed_epoch;
        self.commit_changed_rects.reserve(pass1.len());
        for &id in pass1 {
            let idx = id.index();
            if idx >= self.commit_changed_marks.len() {
                self.commit_changed_marks.resize(idx + 1, 0);
            }
            if self.commit_changed_marks[idx] != epoch {
                self.commit_changed_marks[idx] = epoch;
                self.commit_changed_rects.push(id);
            }
        }
        false
    }

    /// Merges Pass 2's `changed_rects()` (when `pass2_ran`) into the Pass 1 snapshot so
    /// [`Self::changed_rects`] reports the exact commit-wide union.
    fn finish_commit_changed_rects(&mut self, pass1_was_none: bool, pass2_ran: bool) {
        if pass1_was_none {
            self.commit_changed_override = Some(false);
            return;
        }
        if !pass2_ran {
            self.commit_changed_override = Some(true);
            return;
        }
        let Some(pass2) = self.layout.changed_rects() else {
            self.commit_changed_override = Some(false);
            return;
        };
        let epoch = self.commit_changed_epoch;
        for &id in pass2 {
            let idx = id.index();
            if idx >= self.commit_changed_marks.len() {
                self.commit_changed_marks.resize(idx + 1, 0);
            }
            if self.commit_changed_marks[idx] != epoch {
                self.commit_changed_marks[idx] = epoch;
                self.commit_changed_rects.push(id);
            }
        }
        self.commit_changed_override = Some(true);
    }

    /// Prunes disconnected nodes from `self.interaction` and notifies layout if any surviving
    /// connected ancestor lost `:focus-within` (0-alloc steady state).
    pub(super) fn prune_disconnected_in_store(&mut self, store: &NodeStore) -> bool {
        let detached_focus = self
            .interaction
            .focused()
            .is_some_and(|f| !store.is_connected(f));
        if detached_focus {
            self.focus_dfs_scratch.clear();
            for &anc in self.interaction.focus_chain() {
                if store.is_connected(anc) {
                    self.focus_dfs_scratch.push(anc);
                }
            }
        }
        let changed = self.interaction.prune_disconnected(|id| store.is_connected(id));
        if detached_focus && !self.focus_dfs_scratch.is_empty() {
            let _ = self.layout.sync_interaction_paragraphs(
                store,
                &self.interaction,
                &self.focus_dfs_scratch,
            );
        }
        changed
    }

    /// Reconciles focus deterministically after a committed `NodeStore` mutation and overlay pass.
    ///
    /// Returns `(outcome, layout_rerun)` where `layout_rerun` is `true` if a focus-driven
    /// `StateRules` or inline paragraph change required an additional layout pass.
    pub(super) fn reconcile_focus_after_commit(
        &mut self,
        store: &NodeStore,
        pass1_ran: bool,
    ) -> (FocusRecoveryResult, bool) {
        let last_input = self.interaction.last_input_modality();
        let current_focused = self.interaction.focused();
        // The anchor lives in the tracker that the display oracle reads: lift it out while
        // recovering (moves its buffers, no allocation).
        let mut anchor = core::mem::take(self.interaction.focus_anchor_mut());
        let outcome = resolve_focus_recovery(
            store,
            &cascade_of(&self.layout, &self.interaction),
            &mut anchor,
            last_input,
            current_focused,
            None,
            &mut self.focus_dfs_scratch,
        );
        *self.interaction.focus_anchor_mut() = anchor;

        match outcome {
            FocusRecoveryResult::Unchanged => {
                // Preserve any un-drained `last_focus_transition` from earlier commits in the
                // same batch (e.g. multiple queued remote wire frames drained together).
                (FocusRecoveryResult::Unchanged, false)
            }
            FocusRecoveryResult::Moved {
                previous,
                next,
                modality,
                focus_visible,
            } => {
                let pass1_was_none = pass1_ran && self.snapshot_pass1_changed_rects();
                let is_text = is_text_entry_node(store, next);
                let _ = self
                    .interaction
                    .set_focus_ex_with(Some(next), modality, is_text, |id| store.parent(id));
                self.bump_interaction_epoch();
                let mut layout_rerun = self.sync_interaction_dirty(store);
                if !layout_rerun
                    && (previous.is_some_and(|p| state_rules_touch_layout(store, p))
                        || state_rules_touch_layout(store, next))
                {
                    let _ = self.recompute_layout(store);
                    layout_rerun = true;
                }
                if pass1_ran {
                    self.finish_commit_changed_rects(pass1_was_none, layout_rerun);
                    self.last_layout_ran = true;
                }
                let prev = self
                    .last_focus_transition
                    .map_or(previous, |(orig_prev, _, _)| orig_prev);
                self.last_focus_transition = Some((prev, Some(next), focus_visible));
                (outcome, layout_rerun)
            }
            FocusRecoveryResult::Cleared { previous } => {
                let pass1_was_none = pass1_ran && self.snapshot_pass1_changed_rects();
                let _ = self.interaction.set_focus_ex_with(
                    None,
                    FocusModality::Programmatic,
                    false,
                    |id| store.parent(id),
                );
                self.bump_interaction_epoch();
                let mut layout_rerun = self.sync_interaction_dirty(store);
                if !layout_rerun && state_rules_touch_layout(store, previous) {
                    let _ = self.recompute_layout(store);
                    layout_rerun = true;
                }
                if pass1_ran {
                    self.finish_commit_changed_rects(pass1_was_none, layout_rerun);
                    self.last_layout_ran = true;
                }
                let prev = self
                    .last_focus_transition
                    .map_or(Some(previous), |(orig_prev, _, _)| orig_prev);
                self.last_focus_transition = Some((prev, None, false));
                (outcome, layout_rerun)
            }
        }
    }
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::interaction::FocusModality;
    use nativeview_tables::tables::{Display, Interaction, Layout, register_core_tables};

    use crate::{LaidOutScene, TaffyStoreLayout};

    #[test]
    fn set_focus_in_store_clears_stale_sticky_focus_transition() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (btn_a, btn_b, btn_c) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            let c = tx.create();
            for n in [a, b, c] {
                tx.edit::<Interaction>(n).focusable(true).tab_index(Some(0));
            }
            tx.set_children(NodeId::ROOT, &[a, b, c]);
            tx.commit_into(&mut changes);
            (a, b, c)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        assert!(scene.commit_frame(&store, &changes).layout_ran);
        scene.record_input_modality(FocusModality::Keyboard);
        let _ = scene.set_focus_in_store(&store, Some(btn_a), FocusModality::Keyboard);

        // Hiding `btn_a` produces a pending sticky transition `btn_a -> btn_b`.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(btn_a).display(Display::None);
            tx.commit_into(&mut changes);
        }
        assert!(scene.commit_frame(&store, &changes).layout_ran);
        assert_eq!(scene.interaction.focused(), Some(btn_b));
        assert_eq!(
            scene.last_focus_transition,
            Some((Some(btn_a), Some(btn_b), true))
        );

        // Direct explicit focus on `LaidOutScene` (`HeadlessBackend` path) must clear it.
        let _ = scene.set_focus_in_store(&store, Some(btn_c), FocusModality::Pointer);
        assert_eq!(scene.take_focus_transition(), None);
    }

    #[test]
    fn detaching_live_subtree_clears_focus_capture_hover_and_active() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (branch, btn) = {
            let mut tx = store.tx();
            let branch = tx.create();
            let btn = tx.create();
            tx.edit::<Interaction>(btn).focusable(true).tab_index(Some(0));
            tx.set_children(branch, &[btn]);
            tx.set_children(NodeId::ROOT, &[branch]);
            tx.commit_into(&mut changes);
            (branch, btn)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 });
        let _ = scene.commit_frame(&store, &changes);
        let _ = scene.set_focus_in_store(&store, Some(btn), FocusModality::Keyboard);
        scene.hover_for_test(&store, Some(btn), true);
        scene
            .interaction_tracker_mut()
            .pointers_mut()
            .capture_now(nativeview_engine::tracker::PointerKey::MOUSE, btn, true)
            .unwrap();
        assert_eq!(scene.interaction.focused(), Some(btn));
        assert_eq!(scene.interaction.hovered(), Some(btn));
        assert_eq!(scene.interaction.active(), Some(btn));
        assert_eq!(scene.interaction.captured_node(), Some(btn));

        // Detach `branch` (keeping `branch` and `btn` alive, e.g. Suspense fallback swap).
        {
            let mut tx = store.tx();
            tx.detach_child(branch);
            tx.commit_into(&mut changes);
        }
        assert!(store.is_live(btn) && !store.is_connected(btn));
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), None);
        assert_eq!(scene.interaction.captured_node(), None);
        assert!(!scene.interaction.hovered_chain().contains(&btn));
        assert!(!scene.interaction.active_chain().contains(&btn));
    }
}
