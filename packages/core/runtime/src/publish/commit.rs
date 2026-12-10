//! Bounded 2-pass pre-publish commit loop (`MAX_LAYOUT_FEEDBACK_PASSES = 2`) for
//! [`RuntimeInner::commit_and_publish_for_tick`]: runs Pass 0 layout, dispatches changed per-node
//! `LayoutEvent::Layout` rects, performs at most 1 follow-up same-frame render + relayout pass
//! while preserving Pass 0's incremental `SceneDelta` carry, and publishes one converged
//! `NvSceneView`.

use nativeview_abi::{SurfaceId, NV_LAYOUT_FLAG_SCROLL_ONLY};
use nativeview_store::ChangeSet;

use crate::builder::{RuntimeError, Timer};
use crate::state::{changes_affect_layout, RuntimeInner, MAX_LAYOUT_FEEDBACK_PASSES};

impl RuntimeInner {
    /// Commits pending changes into `LaidOutScene`, delivers per-node `LayoutEvent::Layout`
    /// notifications to the attached app with at most 1 follow-up same-frame relayout pass
    /// (`MAX_LAYOUT_FEEDBACK_PASSES = 2` total), and publishes one converged `NvSceneView`.
    /// Returns `true` when Pass 1 additionally invalidated intrinsic layout dimensions.
    pub(crate) fn commit_and_publish_for_tick(
        &mut self,
        has_changes: bool,
        surface_id: SurfaceId,
        now_ms: u64,
    ) -> Result<bool, RuntimeError> {
        if self.state.scene.is_none() {
            self.state.frame_id = self.state.frame_id.next();
            self.state.metrics.frame_id = self.state.frame_id.raw();
            self.state.needs_publish = false;
            return Ok(false);
        }

        let next_frame = self.state.frame_id.next();
        self.state.invalidate_published_view();
        self.state.pass0_delta_carry.clear();

        let mut pass0_changes = if has_changes {
            std::mem::take(&mut self.state.merged_changes)
        } else {
            std::mem::take(&mut self.state.empty_changes)
        };

        let outcome_0 = {
            let (store, _, state) = self.split_store_and_state();
            state.adopt_store(store);
            let t_lay = Timer::start();
            let outcome = state
                .scene
                .as_mut()
                .expect("checked scene.is_some()")
                .commit_frame(store, &pass0_changes);
            state.metrics.layout_us = t_lay.elapsed_us();
            outcome
        };

        let mut pass1_layout_invalidated = false;
        let mut laid_out = outcome_0.layout_ran;
        let mut latest_layout_ran = outcome_0.layout_ran;
        let mut scroll_only = outcome_0.scroll_only_anchor_update;
        let mut publish_from_pass1 = false;
        let mut pass1_committed = false;
        let mut pass1_changes_opt: Option<ChangeSet> = None;

        debug_assert_eq!(MAX_LAYOUT_FEEDBACK_PASSES, 2);
        if self.dispatch_changed_layout_events(&pass0_changes, surface_id, now_ms) {
            let epoch_before_pass1 = self.state.scene_epoch;
            if let Some(scene) = self.state.scene.as_ref() {
                self.state
                    .pass0_delta_carry
                    .capture(scene, outcome_0.layout_ran);
            }

            self.state.merged_changes = std::mem::take(&mut self.state.pass1_changes);
            self.state.needs_render = true;
            let mut pass1_has_changes = false;
            let render_res = self.pump_app_renders(next_frame, &mut pass1_has_changes);
            let pass1_changes = std::mem::take(&mut self.state.merged_changes);

            if let Err(err) = render_res {
                self.state.pass1_changes = pass1_changes;
                if has_changes {
                    self.state.merged_changes = pass0_changes;
                } else {
                    self.state.empty_changes = pass0_changes;
                }
                self.state.pass0_delta_carry.clear();
                return Err(err);
            }

            if pass1_has_changes {
                pass1_committed = true;
                if self.state.intrinsic_size_dirty || changes_affect_layout(&pass1_changes) {
                    pass1_layout_invalidated = true;
                    self.state.intrinsic_size_dirty = false;
                }
                let outcome_1 = {
                    let (store, _, state) = self.split_store_and_state();
                    state
                        .tick_hooks
                        .refresh_active_with_store(store, &pass1_changes, now_ms);
                    let _ = state.tick_hooks.take_publish_dirty();
                    state.adopt_store(store);
                    if state.scene_epoch != epoch_before_pass1 {
                        state.pass0_delta_carry.clear();
                    }
                    let t_lay = Timer::start();
                    let outcome = state
                        .scene
                        .as_mut()
                        .expect("checked scene.is_some()")
                        .commit_frame(store, &pass1_changes);
                    state.metrics.layout_us =
                        state.metrics.layout_us.saturating_add(t_lay.elapsed_us());
                    outcome
                };

                let epoch_reset = self.state.scene_epoch != epoch_before_pass1;
                if epoch_reset {
                    laid_out = outcome_1.layout_ran;
                    latest_layout_ran = outcome_1.layout_ran;
                    scroll_only = outcome_1.scroll_only_anchor_update;
                } else {
                    laid_out |= outcome_1.layout_ran;
                    latest_layout_ran = outcome_1.layout_ran;
                    scroll_only = scroll_only
                        && (!outcome_1.layout_ran || outcome_1.scroll_only_anchor_update);
                }

                if has_changes && !epoch_reset {
                    pass0_changes.merge_from(&pass1_changes);
                } else {
                    publish_from_pass1 = true;
                }
            } else {
                self.state.pass0_delta_carry.clear();
            }
            pass1_changes_opt = Some(pass1_changes);
        }

        let layout_flags = if scroll_only {
            NV_LAYOUT_FLAG_SCROLL_ONLY
        } else {
            0
        };
        self.state.frame_id = next_frame;
        {
            let (store, resources, state) = self.split_store_and_state();
            let publish_changes = if publish_from_pass1 {
                pass1_changes_opt.as_ref().expect("set when publish_from_pass1")
            } else {
                &pass0_changes
            };
            state.publish_scene_with_carry(
                store,
                resources,
                publish_changes,
                laid_out,
                latest_layout_ran,
                layout_flags,
                Some(now_ms),
            );
        }

        // Pass 1 feedback runs after publishing Pass 1's consistent `(store, scene)` snapshot so
        // an app cannot mutate its direct store mid-publish; any further dirtiness defers to the
        // next tick via `needs_render` (strictly bounded by `MAX_LAYOUT_FEEDBACK_PASSES = 2`).
        if pass1_committed
            && let Some(ref pass1_changes) = pass1_changes_opt
            && self.dispatch_changed_layout_events(pass1_changes, surface_id, now_ms)
        {
            self.state.needs_render = true;
        }

        if let Some(pass1_changes) = pass1_changes_opt {
            self.state.pass1_changes = pass1_changes;
        }
        if has_changes {
            self.state.merged_changes = pass0_changes;
        } else {
            self.state.empty_changes = pass0_changes;
        }
        Ok(pass1_layout_invalidated)
    }
}
