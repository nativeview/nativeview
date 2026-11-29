//! Post-commit deterministic focus recovery and `:focus-visible` reconciliation on [`LaidOutScene`].

use nve_engine::{FocusRecoveryResult, is_text_entry_node, resolve_focus_recovery};
use nve_store::{NodeId, NodeStore};
use nve_tables::interaction::FocusModality;
use nve_tables::tables::{
    GridItem, GridLayout, Interaction, Layout as LayoutTable, StateRules, Typography,
};

use crate::StoreLayoutEngine;

use super::LaidOutScene;

#[inline]
fn node_state_rules_touch_layout(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) {
        return false;
    }
    let Some(res) = store
        .try_row::<Interaction>(id)
        .map(|i| i.state_rules())
        .filter(|r| !r.is_none())
    else {
        return false;
    };
    let Some(rules) = store.resource::<StateRules>(res) else {
        return false;
    };
    rules.iter().any(|(_, patch)| {
        patch.has_table::<LayoutTable>()
            || patch.has_table::<GridLayout>()
            || patch.has_table::<GridItem>()
            || patch.has_table::<Typography>()
    })
}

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

    /// Reconciles focus deterministically after a committed `NodeStore` mutation and overlay pass.
    ///
    /// Returns `(outcome, layout_rerun)` where `layout_rerun` is `true` if a focus-driven
    /// `StateRules` or inline paragraph change required an additional layout pass.
    pub(super) fn reconcile_focus_after_commit(
        &mut self,
        store: &NodeStore,
    ) -> (FocusRecoveryResult, bool) {
        let last_input = self.interaction.last_input_modality();
        let current_focused = self.interaction.focused();
        let outcome = resolve_focus_recovery(
            store,
            self.interaction.focus_anchor_mut(),
            last_input,
            current_focused,
            None,
            &mut self.focus_dfs_scratch,
        );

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
                let is_text = is_text_entry_node(store, next);
                let _ = self.interaction.set_focus_ex(Some(next), modality, is_text);
                self.bump_interaction_epoch();
                let mut layout_rerun = false;
                let dirty = self.interaction.last_dirty();
                if !dirty.is_empty() {
                    let (dirty_layout_paras, _) =
                        self.layout
                            .sync_interaction_paragraphs(store, &self.interaction, dirty);
                    if !dirty_layout_paras.is_empty() {
                        layout_rerun = true;
                    }
                }
                if !layout_rerun
                    && (previous.is_some_and(|p| node_state_rules_touch_layout(store, p))
                        || node_state_rules_touch_layout(store, next))
                {
                    layout_rerun = true;
                }
                if layout_rerun {
                    let _ = self.recompute_layout(store);
                }
                let prev = self
                    .last_focus_transition
                    .map_or(previous, |(orig_prev, _, _)| orig_prev);
                self.last_focus_transition = Some((prev, Some(next), focus_visible));
                (outcome, layout_rerun)
            }
            FocusRecoveryResult::Cleared { previous } => {
                let _ = self
                    .interaction
                    .set_focus_ex(None, FocusModality::Programmatic, false);
                self.bump_interaction_epoch();
                let mut layout_rerun = false;
                let dirty = self.interaction.last_dirty();
                if !dirty.is_empty() {
                    let (dirty_layout_paras, _) =
                        self.layout
                            .sync_interaction_paragraphs(store, &self.interaction, dirty);
                    if !dirty_layout_paras.is_empty() {
                        layout_rerun = true;
                    }
                }
                if !layout_rerun && node_state_rules_touch_layout(store, previous) {
                    layout_rerun = true;
                }
                if layout_rerun {
                    let _ = self.recompute_layout(store);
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

#[cfg(test)]
mod tests {
    use nve_engine::Viewport;
    use nve_store::{ChangeSet, NodeId, NodeStore};
    use nve_tables::interaction::FocusModality;
    use nve_tables::tables::{Display, Interaction, Layout, register_core_tables};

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
}
