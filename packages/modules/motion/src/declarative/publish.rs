//! Publish-time override composition for [`DeclarativeMotionTickHook`]: every node that animates,
//! holds an exit pose, follows a scroll timeline, holds a keyframe pose, or has a layout
//! projection pose is emitted exactly once per publish with its full composed override.

use nativeview_abi::{NodeId, NV_BOX_KIND_BOX};
use nativeview_engine::{FrameTickHook, NodePublishOverride, TickDemand};

use super::compositor;
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    pub(super) fn step_active_slots(
        &mut self,
        dt_s: f32,
        woken_early: bool,
        is_live: impl Fn(NodeId) -> bool,
    ) -> TickDemand {
        let scheduled_after_ms = self.pending_after_ms.take();
        if self.active_slots.is_empty() {
            return TickDemand::Idle;
        }
        let caps = self.compositor_anim_caps;
        let deadline_dt_s = if woken_early {
            dt_s
        } else {
            scheduled_after_ms.map_or(dt_s, |ms| (ms as f32 / 1000.0).max(dt_s))
        };
        let pref = self.shared.preference();
        let mut i = 0usize;
        while i < self.active_slots.len() {
            let idx = self.active_slots[i];
            let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
                self.active_slots.swap_remove(i);
                continue;
            };
            if !is_live(state.id) {
                self.untrack_slot(idx, false);
                continue;
            }
            let id = state.id;
            let slot_all_offloaded =
                caps != 0 && !matches!(compositor::compute_slot_demand(state, caps), TickDemand::NextFrame);
            let step_dt = if slot_all_offloaded { deadline_dt_s } else { dt_s };
            let (moved, settled, rect_settled) = state.step(step_dt, pref);
            let now_holding_exit = state.exit_hold.is_some() && !state.in_exit_hold_list;
            if (moved && !slot_all_offloaded) || now_holding_exit {
                self.publish_dirty = true;
            }
            let settled_exit = state.settled_presence_exit();
            if settled_exit.is_some() {
                state.presence_exit_reported = true;
            }
            let still_active = state.has_active();
            if !still_active {
                state.in_active_list = false;
                self.active_slots.swap_remove(i);
            } else {
                i += 1;
            }
            self.emit_settled(id, settled, rect_settled);
            if let Some(token) = settled_exit {
                crate::presence::settle_exit(token);
            }
            if now_holding_exit {
                self.mark_exit_hold_slot(idx);
            }
        }
        let d = self.demand();
        self.record_demand(d)
    }

    /// Laid-out `[width, height]` of slot `idx` (zero before the first layout).
    #[inline]
    pub(super) fn box_size(&self, idx: usize) -> [f32; 2] {
        match (self.cached_rects.get(idx), self.cached_box_kinds.get(idx)) {
            (Some(r), Some(&NV_BOX_KIND_BOX)) if r.is_finite() => [r.width.max(0.0), r.height.max(0.0)],
            _ => [0.0; 2],
        }
    }

    /// Emits every published override once (active slots first, then exit holds, scroll-driven
    /// values, and held keyframe poses of idle slots) and clears active slots' start deferral.
    pub(super) fn for_each_override(&mut self, mut emit: impl FnMut(NodePublishOverride)) {
        self.publish_dirty = false;
        let caps = self.compositor_anim_caps;
        for i in 0..self.active_slots.len() {
            let idx = self.active_slots[i];
            let size = self.box_size(idx);
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                let ov = state.compose_override(size, caps);
                state.clear_just_started();
                if let Some(mut ov) = ov {
                    self.patch_projection(&mut ov);
                    emit(ov);
                }
            }
        }
        for lists in 0..3 {
            let list = match lists {
                0 => self.exit_hold_slots.len(),
                1 => self.scroll_driven_slots.len(),
                _ => self.keyframe_slots.len(),
            };
            for i in 0..list {
                let idx = match lists {
                    0 => self.exit_hold_slots[i],
                    1 => self.scroll_driven_slots[i],
                    _ => self.keyframe_slots[i],
                };
                let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
                    continue;
                };
                // Emit each idle slot from the first list that holds it.
                let earlier = state.in_active_list
                    || (lists > 0 && state.in_exit_hold_list)
                    || (lists > 1 && state.in_scroll_driven_list);
                if !earlier && let Some(mut ov) = state.compose_override(self.box_size(idx), caps) {
                    self.patch_projection(&mut ov);
                    emit(ov);
                }
            }
        }
        self.emit_projection(emit);
    }
}
