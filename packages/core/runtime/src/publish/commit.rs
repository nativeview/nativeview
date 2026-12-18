//! Bounded multi-pass pre-publish commit loop (`MAX_LAYOUT_FEEDBACK_PASSES = 4`) for
//! [`RuntimeInner::commit_and_publish_for_tick`]: runs Pass 0 layout, dispatches changed per-node
//! `LayoutEvent::Layout` rects, runs up to `MAX_LAYOUT_FEEDBACK_PASSES - 1` follow-up same-frame
//! render + relayout settle passes (exiting immediately once feedback stabilizes) while
//! preserving prior passes' incremental `SceneDelta` carry, and publishes one converged
//! `NvSceneView`.

use nativeview_abi::{SurfaceId, NV_LAYOUT_FLAG_SCROLL_ONLY};

use super::PublishFrame;
use crate::builder::{RuntimeError, Timer};
use crate::state::{changes_affect_layout, RuntimeInner, MAX_LAYOUT_FEEDBACK_PASSES};

impl RuntimeInner {
    /// Commits pending changes into `LaidOutScene`, delivers per-node `LayoutEvent::Layout`
    /// notifications to the attached app with up to `MAX_LAYOUT_FEEDBACK_PASSES - 1` follow-up
    /// same-frame relayout settle passes (`MAX_LAYOUT_FEEDBACK_PASSES = 4` total), and publishes
    /// one converged `NvSceneView`. Returns `true` when any follow-up pass additionally
    /// invalidated intrinsic layout dimensions.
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

        let mut accumulated_changes = std::mem::take(&mut self.state.merged_changes);
        if !has_changes {
            accumulated_changes.copy_from(&self.state.empty_changes);
        }
        let mut has_accumulated = has_changes;

        let outcome_0 = {
            let (store, _, state) = self.split_store_and_state();
            state.adopt_store(store);
            let t_lay = Timer::start();
            let outcome = state
                .scene
                .as_mut()
                .expect("checked scene.is_some()")
                .commit_frame(store, &accumulated_changes);
            state.metrics.layout_us = t_lay.elapsed_us();
            outcome
        };

        let mut follow_up_layout_invalidated = false;
        let mut laid_out = outcome_0.layout_ran;
        let mut latest_layout_ran = outcome_0.layout_ran;
        let mut scroll_only = outcome_0.scroll_only_anchor_update;
        let mut step_changes = std::mem::take(&mut self.state.pass1_changes);
        let mut last_committed_is_step = false;
        let mut reached_pass_cap = false;

        for pass in 1..MAX_LAYOUT_FEEDBACK_PASSES {
            let prev_dirty = if last_committed_is_step {
                self.dispatch_changed_layout_events(&step_changes, surface_id, now_ms)
            } else {
                self.dispatch_changed_layout_events(&accumulated_changes, surface_id, now_ms)
            };
            if !prev_dirty {
                break;
            }

            let epoch_before_pass = self.state.scene_epoch;
            self.state.merged_changes = step_changes;
            self.state.needs_render = true;
            let mut step_has_changes = false;
            let render_res = self.pump_app_renders(next_frame, &mut step_has_changes);
            step_changes = std::mem::take(&mut self.state.merged_changes);

            if let Err(err) = render_res {
                self.state.pass1_changes = step_changes;
                self.state.merged_changes = accumulated_changes;
                self.state.pass0_delta_carry.clear();
                return Err(err);
            }

            if !step_has_changes {
                break;
            }

            if self.state.intrinsic_size_dirty || changes_affect_layout(&step_changes) {
                follow_up_layout_invalidated = true;
                self.state.intrinsic_size_dirty = false;
            }

            let outcome = {
                let (store, _, state) = self.split_store_and_state();
                state
                    .tick_hooks
                    .refresh_active_with_store(store, &step_changes, now_ms);
                let _ = state.tick_hooks.take_publish_dirty();
                state.adopt_store(store);
                if state.scene_epoch != epoch_before_pass {
                    state.pass0_delta_carry.clear();
                } else if let Some(scene) = state.scene.as_ref() {
                    state
                        .pass0_delta_carry
                        .accumulate(scene, latest_layout_ran);
                }
                let t_lay = Timer::start();
                let outcome = state
                    .scene
                    .as_mut()
                    .expect("checked scene.is_some()")
                    .commit_frame(store, &step_changes);
                state.metrics.layout_us =
                    state.metrics.layout_us.saturating_add(t_lay.elapsed_us());
                outcome
            };

            let epoch_reset = self.state.scene_epoch != epoch_before_pass;
            if epoch_reset {
                laid_out = outcome.layout_ran;
                latest_layout_ran = outcome.layout_ran;
                scroll_only = outcome.scroll_only_anchor_update;
                accumulated_changes.copy_from(&step_changes);
                has_accumulated = true;
            } else {
                laid_out |= outcome.layout_ran;
                latest_layout_ran = outcome.layout_ran;
                scroll_only = scroll_only
                    && (!outcome.layout_ran || outcome.scroll_only_anchor_update);
                if has_accumulated {
                    accumulated_changes.merge_from(&step_changes);
                } else {
                    accumulated_changes.copy_from(&step_changes);
                    has_accumulated = true;
                }
            }
            last_committed_is_step = true;
            if pass + 1 == MAX_LAYOUT_FEEDBACK_PASSES {
                reached_pass_cap = true;
            }
        }

        let layout_flags = if scroll_only {
            NV_LAYOUT_FLAG_SCROLL_ONLY
        } else {
            0
        };
        self.state.frame_id = next_frame;
        {
            let (store, resources, state) = self.split_store_and_state();
            state.publish_scene_with_carry(
                store,
                resources,
                PublishFrame {
                    changes: &accumulated_changes,
                    laid_out,
                    latest_layout_ran,
                    layout_flags,
                    now_ms: Some(now_ms),
                },
            );
        }

        // If the final bounded settle pass committed changes, deliver its layout feedback after
        // publishing the consistent `(store, scene)` snapshot so oscillating observers defer
        // cleanly to the next tick via `needs_render` (strictly bounded by `MAX_LAYOUT_FEEDBACK_PASSES`).
        if reached_pass_cap
            && self.dispatch_changed_layout_events(&step_changes, surface_id, now_ms)
        {
            self.state.needs_render = true;
        }

        self.state.pass1_changes = step_changes;
        self.state.merged_changes = accumulated_changes;
        Ok(follow_up_layout_invalidated)
    }
}
