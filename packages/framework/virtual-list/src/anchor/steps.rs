//! Internal anchoring step helpers for [`super::AnchorEngine`]: initial-anchor reveal,
//! multi-step `scroll_to_index` convergence, MVCP target resolution, and predicted clamp emission.

use crate::estimator::ItemKey;
use crate::layout::{IndexCatalog, VirtualLayout};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

use super::types::{
    AdjustmentReason, AnchorAction, AnchorSnapshot, InitialAnchor, RevealPhase,
};
use super::AnchorEngine;

impl AnchorEngine {
    pub(super) fn step_initial_anchor<L, F>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        prev_scroll_signed: i64,
        current_scroll: Px16Sum,
        max_scroll: Px16Sum,
        resolve_key: &F,
    ) -> AnchorAction
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let shrunk_past_max =
            prev_scroll_signed > 0 && (prev_scroll_signed as u64) > max_scroll.raw();
        let target = match self.config.initial_anchor {
            InitialAnchor::Start => {
                self.reveal_phase = RevealPhase::Revealed;
                return self.clamp_if_shrunk(shrunk_past_max, prev_scroll_signed, max_scroll);
            }
            InitialAnchor::End if sizes.is_empty() => {
                return self.clamp_if_shrunk(shrunk_past_max, prev_scroll_signed, max_scroll);
            }
            InitialAnchor::End => max_scroll,
            InitialAnchor::Index(_, _) | InitialAnchor::Snapshot(_) if sizes.is_empty() => {
                return self.clamp_if_shrunk(shrunk_past_max, prev_scroll_signed, max_scroll);
            }
            InitialAnchor::Index(idx, align) => layout
                .scroll_target_for_index(
                    idx,
                    align,
                    sizes,
                    self.session.viewport_main_px16,
                    current_scroll,
                )
                .unwrap_or(Px16Sum::ZERO),
            InitialAnchor::Snapshot(snap) => self
                .compute_anchor_target(layout, sizes, snap, resolve_key)
                .map(|(_, target)| target.min(max_scroll))
                .unwrap_or_else(|| {
                    layout
                        .scroll_target_for_index(
                            snap.last_index.min(sizes.len().saturating_sub(1)),
                            crate::layout::ScrollAlign::Start,
                            sizes,
                            self.session.viewport_main_px16,
                            current_scroll,
                        )
                        .unwrap_or(Px16Sum::ZERO)
                }),
        };

        let unclamped_prev = Px16Sum(prev_scroll_signed.max(0) as u64);
        if (target.abs_diff(unclamped_prev) > Px16Sum::from_px16(Px16::MIN_ITEM)
            || shrunk_past_max)
            && self.initial_steps < 6
        {
            self.initial_steps += 1;
            self.initial_quiet_passes = 0;
            return self.emit_adjust(
                target,
                prev_scroll_signed,
                max_scroll,
                AdjustmentReason::InitialAnchor,
            );
        }

        self.initial_quiet_passes += 1;
        if self.initial_quiet_passes >= 1 || self.initial_steps >= 6 {
            self.reveal_phase = RevealPhase::Revealed;
            if matches!(self.config.initial_anchor, InitialAnchor::End)
                && self.config.stick_to_end.enabled
            {
                self.stuck_to_end = true;
            }
        }
        self.clamp_if_shrunk(shrunk_past_max, prev_scroll_signed, max_scroll)
    }

    #[inline]
    pub(super) fn clamp_if_shrunk(
        &mut self,
        shrunk_past_max: bool,
        prev_scroll_signed: i64,
        max_scroll: Px16Sum,
    ) -> AnchorAction {
        if shrunk_past_max {
            self.emit_adjust(
                max_scroll,
                prev_scroll_signed,
                max_scroll,
                AdjustmentReason::NativeClampShrink,
            )
        } else {
            AnchorAction::None
        }
    }

    pub(super) fn step_scroll_to<L: VirtualLayout + ?Sized>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        prev_scroll_signed: i64,
        current_scroll: Px16Sum,
        max_scroll: Px16Sum,
    ) -> Option<AnchorAction> {
        let mut st = self.scroll_to?;
        // Only what the pinned headers leave free counts as the viewport.
        let covered = st.covered_px16.min(self.session.viewport_main_px16);
        let Some(target) = layout.scroll_target_for_index(
            st.index,
            st.align,
            sizes,
            self.session.viewport_main_px16.saturating_sub(covered),
            current_scroll.saturating_add_px16(covered),
        ) else {
            self.scroll_to = None;
            return None;
        };
        let target = target.saturating_sub_px16(covered);

        let shrunk_past_max =
            prev_scroll_signed > 0 && (prev_scroll_signed as u64) > max_scroll.raw();
        let within_tol = target.abs_diff(current_scroll) <= Px16Sum::from_px16(st.tolerance_px16);
        if (within_tol && sizes.is_measured(st.index) && !shrunk_past_max)
            || st.steps_taken >= st.max_steps
        {
            self.scroll_to = None;
            return None;
        }

        st.steps_taken += 1;
        self.scroll_to = Some(st);
        if target == current_scroll && !shrunk_past_max {
            return Some(AnchorAction::None);
        }
        Some(self.emit_adjust(
            target,
            prev_scroll_signed,
            max_scroll,
            AdjustmentReason::ScrollToIndex,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_mvcp<L, F>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        current_scroll: Px16Sum,
        prev_scroll_signed: i64,
        max_scroll: Px16Sum,
        resolve_key: &F,
        reason: AdjustmentReason,
    ) -> AnchorAction
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let Some(anchor) = self.anchor else {
            return AnchorAction::None;
        };
        let Some((new_idx, desired)) =
            self.compute_anchor_target(layout, sizes, anchor, resolve_key)
        else {
            return AnchorAction::None;
        };
        let clamped_target = desired.min(max_scroll);
        if let Some(a) = &mut self.anchor {
            a.last_index = new_idx;
        }
        if clamped_target == current_scroll {
            return AnchorAction::None;
        }
        self.emit_adjust(clamped_target, prev_scroll_signed, max_scroll, reason)
    }

    pub(super) fn compute_anchor_target<L, F>(
        &self,
        layout: &L,
        sizes: &SizeModel,
        anchor: AnchorSnapshot,
        resolve_key: &F,
    ) -> Option<(usize, Px16Sum)>
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let new_idx = resolve_key(anchor.key, anchor.last_index)?;
        let catalog = IndexCatalog::new(sizes.len());
        let frame = layout.item_frame(new_idx, sizes, &catalog, Px16::ZERO)?;
        let edge = if anchor.anchor_end_edge {
            frame.main_end_px16()
        } else {
            frame.main_offset_px16
        };
        let desired = edge.apply_signed_delta(anchor.edge_offset_px16.saturating_neg());
        Some((new_idx, desired))
    }

    pub(super) fn emit_adjust(
        &mut self,
        target: Px16Sum,
        prev_scroll_signed: i64,
        max_scroll: Px16Sum,
        reason: AdjustmentReason,
    ) -> AnchorAction {
        let target_signed = target.raw().min(i64::MAX as u64) as i64;
        let delta = target_signed.saturating_sub(prev_scroll_signed);
        let native_clamped = if prev_scroll_signed <= 0 {
            0i64
        } else {
            (prev_scroll_signed as u64)
                .min(max_scroll.raw())
                .min(i64::MAX as u64) as i64
        };
        let clamped_delta = target_signed.saturating_sub(native_clamped);
        self.session.scroll_signed_px16 = target_signed;
        AnchorAction::Adjust {
            target_scroll_px16: target,
            delta_px16: delta,
            clamped_delta_px16: clamped_delta,
            reason,
        }
    }
}
