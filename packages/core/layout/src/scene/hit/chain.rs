//! Clip-chain evaluation of one [`PlanHitWalk`]: verifies a point against every containing-block
//! clip on the way to an item and accumulates sticky, top-layer and scroll offsets. Zero
//! steady-state allocations at any depth (inline up to 64, reusable scratch beyond).

use nativeview_store::NodeId;

use crate::StoreLayoutEngine;

use super::overrides::HitOverrides;
use super::walk::PlanHitWalk;
use super::super::stacking::ClipScrollIdx;

const MAX_INLINE_CLIP_CHAIN: usize = 64;

impl<L: StoreLayoutEngine, O: HitOverrides> PlanHitWalk<'_, L, O> {
    /// Collects `(verified_clip -> target_clip]` into `stack_buf` (inline up to 64) or
    /// `clip_chain` overflow, returning `(reached_verified, len, use_overflow)`.
    #[inline]
    fn collect_clip_chain(
        &self,
        verified_clip: ClipScrollIdx,
        target_clip: ClipScrollIdx,
        stack_buf: &mut [ClipScrollIdx; MAX_INLINE_CLIP_CHAIN],
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> (bool, usize, bool) {
        let mut len = 0usize;
        let mut use_overflow = false;
        let mut cur = target_clip;
        let mut reached_verified = cur == verified_clip;
        while cur.is_some() && !reached_verified {
            if len < MAX_INLINE_CLIP_CHAIN {
                stack_buf[len] = cur;
                len += 1;
            } else {
                if !use_overflow {
                    clip_chain.clear();
                    clip_chain.extend_from_slice(stack_buf);
                    use_overflow = true;
                }
                clip_chain.push(cur);
            }
            cur = self.plan.clips[cur.index()].parent;
            if cur == verified_clip {
                reached_verified = true;
            }
        }
        (reached_verified, len, use_overflow)
    }

    /// Verifies every clip node on `(verified_clip -> target_clip]` against `point` and accumulates
    /// all sticky/top-layer/scroll offsets along the chain. Zero steady-state heap allocations at
    /// any depth (inline up to 64, reusable `clip_chain` scratch beyond 64).
    pub(super) fn eval_clip_chain(
        &self,
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        target_clip: ClipScrollIdx,
        point: (f32, f32),
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> Option<(f32, f32)> {
        if target_clip == verified_clip {
            return Some(verified_offset);
        }
        let mut stack_buf = [ClipScrollIdx::NONE; MAX_INLINE_CLIP_CHAIN];
        let (reached_verified, len, use_overflow) =
            self.collect_clip_chain(verified_clip, target_clip, &mut stack_buf, clip_chain);
        let mut offset = if reached_verified { verified_offset } else { (0.0, 0.0) };
        let chain: &[ClipScrollIdx] = if use_overflow {
            clip_chain.as_slice()
        } else {
            &stack_buf[..len]
        };
        for &cs_idx in chain.iter().rev() {
            let cs = self.plan.clips[cs_idx.index()];
            let (rect, delta) =
                self.box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())?;
            let wx = rect.x + offset.0 + delta.0;
            let wy = rect.y + offset.1 + delta.1;
            if cs.clips()
                && cs.owner != NodeId::ROOT
                && (rect.width <= 0.0
                    || rect.height <= 0.0
                    || point.0 < wx
                    || point.0 > wx + rect.width
                    || point.1 < wy
                    || point.1 > wy + rect.height)
            {
                return None;
            }
            if cs.has_clip_path()
                && !self.point_in_clip(
                    cs.owner,
                    point.0 - wx,
                    point.1 - wy,
                    rect.width,
                    rect.height,
                )
            {
                return None;
            }
            if cs.clips()
                && cs.has_border_shape()
                && !self.scene.point_in_border_shape(
                    self.store,
                    cs.owner,
                    point.0 - wx,
                    point.1 - wy,
                    rect.width,
                    rect.height,
                )
            {
                return None;
            }
            let (sx, sy) = if cs.has_scroll() {
                self.scene.compositor_scroll_shift(self.store, cs.owner)
            } else {
                (0.0, 0.0)
            };
            offset = (offset.0 + delta.0 - sx, offset.1 + delta.1 - sy);
        }
        Some(offset)
    }

    /// Accumulates sticky/top-layer/scroll offsets along `(verified_clip -> target_clip]` without
    /// testing intermediate overflow clip boxes (used to anchor a stacking scope's own `clip-path`
    /// even when escaping positioned descendants lower `entry_clip` above `scope.clip_scroll`).
    pub(super) fn eval_clip_offset_only(
        &self,
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        target_clip: ClipScrollIdx,
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> Option<(f32, f32)> {
        if target_clip == verified_clip {
            return Some(verified_offset);
        }
        let mut stack_buf = [ClipScrollIdx::NONE; MAX_INLINE_CLIP_CHAIN];
        let (reached_verified, len, use_overflow) =
            self.collect_clip_chain(verified_clip, target_clip, &mut stack_buf, clip_chain);
        let mut offset = if reached_verified { verified_offset } else { (0.0, 0.0) };
        let chain: &[ClipScrollIdx] = if use_overflow {
            clip_chain.as_slice()
        } else {
            &stack_buf[..len]
        };
        for &cs_idx in chain.iter().rev() {
            let cs = self.plan.clips[cs_idx.index()];
            let (_, delta) =
                self.box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())?;
            let (sx, sy) = if cs.has_scroll() {
                self.scene.compositor_scroll_shift(self.store, cs.owner)
            } else {
                (0.0, 0.0)
            };
            offset = (offset.0 + delta.0 - sx, offset.1 + delta.1 - sy);
        }
        Some(offset)
    }
}
