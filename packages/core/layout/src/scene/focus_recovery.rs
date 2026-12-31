//! Post-commit deterministic focus recovery and `:focus-visible` reconciliation on [`LaidOutScene`].

use nativeview_abi::NV_FOCUS_MOVES_BLUR;
use nativeview_engine::{
    FocusRecoveryResult, autofocus_in_subtree, is_focusable_node, is_text_entry_node,
    is_within_subtree, resolve_focus_recovery, snapshot_focus_anchor, topmost_open_modal,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::interaction::{FocusModality, resolve_focus_visible};
use nativeview_tables::tables::{FocusRequestToken, Interaction, Overlay, is_open_overlay};
use crate::StoreLayoutEngine;

use super::style_cascade::state_rules_touch_layout;
use super::{LaidOutScene, cascade_of};

/// Bit layout in `last_focus_request`: bits 0..=1 = `focus_request`, bits 2..=3 = `blur_request`,
/// bit 6 = open overlay, bit 7 = enabled `autofocus`.
const FOCUS_MASK: u8 = 0x03;
const BLUR_SHIFT: u8 = 2;
const BLUR_MASK: u8 = 0x03 << BLUR_SHIFT;
const AUTOFOCUS: u8 = 1 << 7;
const OPEN: u8 = 1 << 6;
/// Counter bitmask in `focus_moves` below `NV_FOCUS_MOVES_BLUR` and above bit 0 (`asked`).
const MOVE_SEQ_MASK: u32 = NV_FOCUS_MOVES_BLUR - 2;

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

    /// The element that a commit gave the focus to, while it still has it (or, when
    /// [`NV_FOCUS_MOVES_BLUR`] is set, the element that requested programmatic blur while focus
    /// stays cleared), and a number that every such move changes. Bit 0 is set when the app asked
    /// for it (`Interaction::focus_request`, `Interaction::autofocus`, roving `tab_index`, or
    /// `Interaction::blur_request`). A host with its own focus follows whenever the number changes.
    #[inline]
    pub fn focus_move(&self) -> (Option<NodeId>, u32) {
        let (target, moves) = self.last_focus_move;
        let active = if (moves & NV_FOCUS_MOVES_BLUR) != 0 {
            self.interaction.focused().is_none()
        } else {
            self.interaction.focused() == target
        };
        (target.filter(|_| active), moves)
    }

    /// Joins what a relayout for the focus has changed (`ran`) with the rects `before` it in the same commit.
    fn finish_focus_rects(&mut self, before: Option<bool>, ran: bool) {
        if before.is_none() {
            return;
        }
        self.commit_changed_override = before;
        if ran {
            self.join_changed_rects();
        }
        self.last_layout_ran = true;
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
        changes: &ChangeSet,
        pass1_ran: bool,
    ) -> (FocusRecoveryResult, bool) {
        let last_input = self.interaction.last_input_modality();
        let current_focused = self.interaction.focused();
        // Prune removed nodes from the edge-triggered `focus_request` / `autofocus` tracking.
        for &removed in &changes.removed {
            let idx = removed.index();
            if self.last_focus_request.get(idx).is_some_and(|&(nid, _)| nid == removed) {
                self.last_focus_request[idx] = (NodeId::NULL, 0);
            }
        }
        // The anchor lives in the tracker that the display oracle reads: lift it out while
        // recovering (moves its buffers, no allocation).
        let mut anchor = core::mem::take(self.interaction.focus_anchor_mut());
        let roving_group = anchor.was_roving_active.then_some(anchor.composite_group).flatten();
        let mut asked = false;
        let mut blur_asked = false;
        let mut outcome = resolve_focus_recovery(
            store,
            &cascade_of(&self.layout, &self.interaction),
            &mut anchor,
            last_input,
            current_focused,
            None,
            &mut self.focus_dfs_scratch,
        );
        // Honor edge-triggered `Interaction::focus_request` / `blur_request` / `autofocus`
        // transitions on changed Interaction rows, and `autofocus` in an overlay that opens (zero
        // work in steady state when neither changed).
        let rows = changes.table(Interaction::slot());
        let overlays = changes.table(Overlay::slot());
        if rows.is_some() || overlays.is_some() {
            let oracle = cascade_of(&self.layout, &self.interaction);
            let scope_root = topmost_open_modal(store, &oracle, &mut self.focus_dfs_scratch)
                .unwrap_or(NodeId::ROOT);
            let seen = &mut self.last_focus_request;
            let (mut requested, mut autofocused): (Option<NodeId>, Option<NodeId>) = (None, None);
            let mut blur_requested = false;
            for &id in rows.map_or(&[][..], |rows| &rows.detached) {
                let _ = exchange_focus_bits(seen, id, !OPEN, 0);
            }
            for &id in overlays.map_or(&[][..], |overlays| &overlays.detached) {
                let _ = exchange_focus_bits(seen, id, OPEN, 0);
            }
            for &id in rows.map_or(&[][..], |rows| &rows.nodes) {
                if !store.is_live(id) {
                    continue;
                }
                let row = store.try_row::<Interaction>(id);
                let tok = row.map_or(FocusRequestToken::None, |i| i.focus_request());
                let blur_tok = row.map_or(FocusRequestToken::None, |i| i.blur_request());
                let autofocus = row.is_some_and(|i| i.autofocus() && !i.disabled());
                let now = (tok as u8)
                    | ((blur_tok as u8) << BLUR_SHIFT)
                    | if autofocus { AUTOFOCUS } else { 0 };
                let before = exchange_focus_bits(seen, id, !OPEN, now);
                let is_request = tok.is_some() && tok as u8 != before & FOCUS_MASK;
                let is_blur_request =
                    blur_tok.is_some() && blur_tok as u8 != (before & BLUR_MASK) >> BLUR_SHIFT;
                if is_blur_request
                    && current_focused.is_some_and(|f| is_within_subtree(store, f, id))
                {
                    blur_requested = true;
                }
                // An element with `autofocus` wins over the one around it (a field in a dialog).
                let has_closer = !is_request && autofocused.is_some_and(|auto| is_within_subtree(store, auto, id));
                if (is_request || (autofocus && before & AUTOFOCUS == 0))
                    && !has_closer
                    && is_focusable_node(store, &oracle, id)
                    && is_within_subtree(store, id, scope_root)
                {
                    *(if is_request { &mut requested } else { &mut autofocused }) = Some(id);
                }
            }
            for &id in overlays.map_or(&[][..], |overlays| &overlays.nodes) {
                let is_open = store.is_live(id) && is_open_overlay(store, id);
                let was_open = exchange_focus_bits(seen, id, OPEN, if is_open { OPEN } else { 0 }) != 0;
                if !is_open || was_open || autofocused.is_some_and(|auto| is_within_subtree(store, auto, id)) {
                    continue;
                }
                autofocused = autofocus_in_subtree(store, &oracle, id, &mut self.focus_dfs_scratch)
                    .filter(|&auto| is_within_subtree(store, auto, scope_root))
                    .or(autofocused);
            }
            // A request for a container (a dialog) means the element in it that has `autofocus`. Else a request wins.
            let inside = |asked: NodeId| autofocused.filter(|&auto| is_within_subtree(store, auto, asked));
            let next = requested.map(|asked| inside(asked).unwrap_or(asked)).or(autofocused);
            if let Some(next) = next {
                snapshot_focus_anchor(
                    store,
                    &oracle,
                    &mut anchor,
                    Some(next),
                    FocusModality::Programmatic,
                    &mut self.focus_dfs_scratch,
                );
                // Suppress synthetic blur/focus when the target already holds focus.
                if current_focused != Some(next) {
                    let fv = resolve_focus_visible(
                        FocusModality::Programmatic,
                        last_input,
                        is_text_entry_node(store, next),
                    );
                    outcome = FocusRecoveryResult::Moved {
                        previous: current_focused,
                        next,
                        modality: FocusModality::Programmatic,
                        focus_visible: fv,
                    };
                    asked = true;
                }
            } else if blur_requested
                && let Some(prev) = current_focused
            {
                snapshot_focus_anchor(
                    store,
                    &oracle,
                    &mut anchor,
                    None,
                    FocusModality::Programmatic,
                    &mut self.focus_dfs_scratch,
                );
                outcome = FocusRecoveryResult::Cleared { previous: prev };
                blur_asked = true;
            }
        }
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
                let before = if pass1_ran { self.join_changed_rects() } else { None };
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
                // Reveal newly focused targets only on active roving-tabindex navigation within
                // the same composite group; recovery and an element that asks for the focus must
                // preserve retained scroll offsets.
                let is_roving_step = !asked
                    && previous.is_some_and(|p| {
                        store
                            .try_row::<Interaction>(p)
                            .and_then(|i| i.tab_index())
                            == Some(-1)
                    })
                    && roving_group.is_some_and(|g| {
                        is_within_subtree(store, next, g)
                            && store
                                .try_row::<Interaction>(next)
                                .and_then(|i| i.tab_index())
                                == Some(0)
                    });
                if is_roving_step
                    && let Some((box_node, target_rect, box_rect)) =
                        self.resolve_box_and_target_rect_with_rect(store, next, &|_, r| r)
                {
                    let _ = self.scroll_into_view_box_with_overrides(
                        store,
                        box_node,
                        box_rect,
                        target_rect,
                        |_, tf| tf,
                        |_, r| r,
                        |scene, sid, tx, ty| {
                            let (cx, cy, changed) = scene.set_scroll_offset_clamped(store, sid, tx, ty);
                            if changed {
                                scene.scroll.tell(sid);
                            }
                            (cx, cy)
                        },
                        None,
                    );
                }
                self.finish_focus_rects(before, layout_rerun);
                let prev = self
                    .last_focus_transition
                    .map_or(previous, |(orig_prev, _, _)| orig_prev);
                self.last_focus_transition = Some((prev, Some(next), focus_visible));
                self.last_focus_move = (Some(next), next_move(self.last_focus_move.1, asked || is_roving_step));
                (outcome, layout_rerun)
            }
            FocusRecoveryResult::Cleared { previous } => {
                let before = if pass1_ran { self.join_changed_rects() } else { None };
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
                self.finish_focus_rects(before, layout_rerun);
                let prev = self
                    .last_focus_transition
                    .map_or(Some(previous), |(orig_prev, _, _)| orig_prev);
                self.last_focus_transition = Some((prev, None, false));
                if blur_asked {
                    self.last_focus_move = (
                        Some(previous),
                        next_move(self.last_focus_move.1, true) | NV_FOCUS_MOVES_BLUR,
                    );
                }
                (outcome, layout_rerun)
            }
        }
    }
}

/// The number of the focus move after the one with the number `moves`: odd if an element `asked` for it, and never 0.
fn next_move(moves: u32, asked: bool) -> u32 {
    ((moves & MOVE_SEQ_MASK).wrapping_add(2) & MOVE_SEQ_MASK).max(2) | u32::from(asked)
}

/// Sets the bits `mask` of what is remembered for `id`, and returns what they were.
fn exchange_focus_bits(seen: &mut Vec<(NodeId, u8)>, id: NodeId, mask: u8, now: u8) -> u8 {
    let idx = id.index();
    let before = seen.get(idx).filter(|&&(nid, _)| nid == id).map_or(0, |&(_, bits)| bits);
    if before & mask != now {
        if idx >= seen.len() {
            seen.resize(idx + 1, (NodeId::NULL, 0));
        }
        seen[idx] = (id, before & !mask | now);
    }
    before & mask
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::interaction::FocusModality;
    use nativeview_tables::tables::{Display, Interaction, Layout, register_core_tables};

    use crate::{LaidOutScene, TaffyStoreLayout};

    #[test]
    fn the_number_of_a_move_is_always_another_one_and_never_none() {
        for (moves, plain, asked) in [(0, 2, 3), (2, 4, 5), (3, 4, 5), (u32::MAX - 1, 2, 3), (u32::MAX, 2, 3)] {
            assert_eq!((super::next_move(moves, false), super::next_move(moves, true)), (plain, asked), "{moves}");
        }
    }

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

    #[test]
    fn focus_request_token_wraparound_dedup_same_target_detach_reset_and_no_recovery_scroll() {
        use nativeview_store::Length;
        use nativeview_tables::tables::{FocusRequestToken, Scroll, ScrollAxes};

        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroller, btn_a, btn_b, btn_dis) = {
            let mut tx = store.tx();
            let s = tx.create();
            let a = tx.create();
            let b = tx.create();
            let d = tx.create();
            tx.edit::<Layout>(s).width(Length::points(200.0)).height(Length::points(100.0));
            tx.edit::<Scroll>(s).axes(ScrollAxes::Vertical);
            tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(40.0)).flex_shrink(0.0);
            tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(400.0)).flex_shrink(0.0);
            tx.edit::<Layout>(d).width(Length::points(100.0)).height(Length::points(40.0)).flex_shrink(0.0);
            tx.edit::<Interaction>(a).focusable(true).tab_index(Some(0));
            tx.edit::<Interaction>(b).focusable(true).tab_index(Some(0));
            tx.edit::<Interaction>(d).focusable(true).disabled(true).tab_index(Some(0));
            tx.set_children(NodeId::ROOT, &[s]);
            tx.set_children(s, &[a, b, d]);
            tx.commit_into(&mut changes);
            (s, a, b, d)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
        let _ = scene.commit_frame(&store, &changes);
        let _ = scene.take_focus_transition();

        // 1. Wraparound A -> B -> C -> A under Keyboard modality inherits focus_visible == true.
        for tok in [
            FocusRequestToken::A,
            FocusRequestToken::B,
            FocusRequestToken::C,
            FocusRequestToken::A,
        ] {
            let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Keyboard);
            let _ = scene.take_focus_transition();
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a).focus_request(tok);
            tx.commit_into(&mut changes);
            let _ = scene.commit_frame(&store, &changes);
            assert_eq!(scene.interaction.focused(), Some(btn_a));
            assert_eq!(scene.take_focus_transition(), Some((Some(btn_b), Some(btn_a), true)));
        }

        // 1b. Pointer modality yields focus_visible == false for programmatic non-text target.
        let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Pointer);
        let _ = scene.take_focus_transition();
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a).focus_request(FocusRequestToken::B);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_a));
        assert_eq!(scene.take_focus_transition(), Some((Some(btn_b), Some(btn_a), false)));

        // 1c. Two same-commit requests where final candidate is disabled: earlier eligible wins.
        let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Pointer);
        let _ = scene.take_focus_transition();
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a).focus_request(FocusRequestToken::C);
            tx.edit::<Interaction>(btn_dis).focus_request(FocusRequestToken::A);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_a));

        // 2. Unrelated Interaction update (token unchanged) does NOT steal focus back.
        let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Keyboard);
        let _ = scene.take_focus_transition();
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a).is_group(true);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_b));
        assert_eq!(scene.take_focus_transition(), None);

        // 3. Same-target request when already focused consumes token WITHOUT spurious transition.
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_b).focus_request(FocusRequestToken::A);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_b));
        assert_eq!(scene.take_focus_transition(), None, "same-target request suppresses spurious transition");

        // 4. Retaining scroll offset: assert non-vacuous initial offset 120.0, then verify
        //    programmatic focus move alone never clobbers retained scroll.
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 120.0);
        assert_eq!(scene.scroll_offset(scroller).1, 120.0, "fixture must scroll to 120.0 before focus move");
        let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Keyboard);
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a).focus_request(FocusRequestToken::A);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_a));
        assert_eq!(scene.scroll_offset(scroller).1, 120.0, "focus move alone must not clobber scroll");

        // 5. Detaching + reattaching Interaction allows re-requesting the same token `A`.
        {
            let mut tx = store.tx();
            tx.detach::<Interaction>(btn_a);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        let _ = scene.set_focus_in_store(&store, Some(btn_b), FocusModality::Keyboard);
        {
            let mut tx = store.tx();
            tx.edit::<Interaction>(btn_a)
                .focusable(true)
                .tab_index(Some(0))
                .focus_request(FocusRequestToken::A);
            tx.commit_into(&mut changes);
        }
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_a));

        // 6. `scene.reset()` clears `last_focus_request` so token `A` fires again on recommit.
        scene.reset();
        let _ = scene.commit_frame(&store, &changes);
        assert_eq!(scene.interaction.focused(), Some(btn_a));
    }
}
