//! Publish-time override composition for [`DeclarativeMotionTickHook`]: every node that animates,
//! holds an exit pose, follows a scroll timeline, holds a keyframe pose, or has a layout
//! projection pose is emitted exactly once per publish with its full composed override.

use nativeview_abi::{NodeId, NV_BOX_KIND_BOX};
use nativeview_engine::{FrameTickHook, TickDemand};

use crate::spring::MotionPreference;

use super::compositor;
use super::state::StepReport;
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    fn step_slot_at(
        &mut self,
        i: &mut usize,
        step_dt: f32,
        slot_all_offloaded: bool,
        pref: MotionPreference,
        on_step: &mut impl FnMut(NodeId, usize, StepReport),
    ) {
        let idx = self.active_slots[*i];
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            self.active_slots.swap_remove(*i);
            return;
        };
        let id = state.id;
        let mut kf_running_before = 0u32;
        if slot_all_offloaded {
            state.keyframes.for_each_track(|t| kf_running_before += u32::from(t.running));
        }
        let report = state.step(step_dt, pref);
        let mut kf_running_after = 0u32;
        if slot_all_offloaded {
            state.keyframes.for_each_track(|t| kf_running_after += u32::from(t.running));
        }
        let now_holding_exit = state.exit_hold.is_some() && !state.in_exit_hold_list;
        let still_active = state.has_active();
        if (report.moved && !slot_all_offloaded)
            || (slot_all_offloaded && (!still_active || kf_running_after < kf_running_before))
            || now_holding_exit
        {
            self.publish_dirty = true;
        }
        let settled_exit = state.settled_presence_exit();
        if settled_exit.is_some() {
            state.presence_exit_reported = true;
        }
        if !still_active {
            state.in_active_list = false;
            self.active_slots.swap_remove(*i);
        } else {
            *i += 1;
        }
        self.emit_settled(id, report.settled, report.rect_settled);
        if let Some(token) = settled_exit {
            crate::presence::settle_exit(token);
        }
        if now_holding_exit {
            self.mark_exit_hold_slot(idx);
        }
        on_step(id, idx, report);
    }

    /// Advances sleeping compositor-offloaded slots by real wall-clock elapsed time before
    /// `on_commit` retargets, pauses, or mixes CPU channels onto the same slot.
    pub(super) fn catch_up_offloaded_slots(&mut self, is_live: impl Fn(NodeId) -> bool) {
        let Some(now_ms) = self.current_now_ms else {
            return;
        };
        let prev = self.last_step_now_ms;
        self.last_step_now_ms = Some(now_ms);
        let caps = self.compositor_anim_caps;
        if caps == 0 || self.active_slots.is_empty() {
            return;
        }
        let Some(last) = prev else {
            return;
        };
        let elapsed_ms = now_ms.saturating_sub(last);
        if elapsed_ms == 0 {
            return;
        }
        let elapsed_s = elapsed_ms as f32 / 1000.0;
        let pref = self.shared.preference();
        let mut i = 0usize;
        while i < self.active_slots.len() {
            let idx = self.active_slots[i];
            let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
                self.active_slots.swap_remove(i);
                continue;
            };
            if !is_live(state.id) {
                self.untrack_slot(idx, false);
                continue;
            }
            let slot_all_offloaded =
                !matches!(compositor::compute_slot_demand(state, caps), TickDemand::NextFrame);
            if slot_all_offloaded {
                self.step_slot_at(&mut i, elapsed_s, true, pref, &mut |_, _, _| {});
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn step_active_slots(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        is_live: impl Fn(NodeId) -> bool,
    ) -> TickDemand {
        self.step_active_slots_with(dt_s, now_ms, is_live, |_, _, _| {})
    }

    pub(super) fn step_active_slots_with(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        is_live: impl Fn(NodeId) -> bool,
        mut on_step: impl FnMut(NodeId, usize, StepReport),
    ) -> TickDemand {
        self.current_now_ms = Some(now_ms);
        let offloaded_dt_s = match self.last_step_now_ms {
            Some(last) if now_ms > last => (now_ms - last) as f32 / 1000.0,
            Some(last) if last == now_ms && now_ms > 0 => 0.0,
            _ => dt_s,
        };
        self.last_step_now_ms = Some(now_ms);
        if self.active_slots.is_empty() {
            return TickDemand::Idle;
        }
        let caps = self.compositor_anim_caps;
        let pref = self.shared.preference();
        let mut i = 0usize;
        while i < self.active_slots.len() {
            let idx = self.active_slots[i];
            let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
                self.active_slots.swap_remove(i);
                continue;
            };
            if !is_live(state.id) {
                self.untrack_slot(idx, false);
                continue;
            }
            let slot_all_offloaded =
                caps != 0 && !matches!(compositor::compute_slot_demand(state, caps), TickDemand::NextFrame);
            let step_dt = if slot_all_offloaded { offloaded_dt_s } else { dt_s };
            self.step_slot_at(&mut i, step_dt, slot_all_offloaded, pref, &mut on_step);
        }
        self.demand()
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
    pub(super) fn for_each_override(&mut self, mut emit: impl FnMut(super::record::MotionOverride)) {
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
        self.emit_projection(|ov| emit(ov.into()));
    }
}
