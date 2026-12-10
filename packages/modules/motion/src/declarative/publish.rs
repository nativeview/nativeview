//! Publish-time override composition for [`DeclarativeMotionTickHook`]: every node that animates,
//! holds an exit pose, follows a scroll timeline, or holds a keyframe pose is emitted exactly once
//! per publish with its full composed override.

use nativeview_abi::NV_BOX_KIND_BOX;
use nativeview_engine::NodePublishOverride;

use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    /// Laid-out `[width, height]` of slot `idx` (zero before the first layout).
    #[inline]
    fn box_size(&self, idx: usize) -> [f32; 2] {
        match (self.cached_rects.get(idx), self.cached_box_kinds.get(idx)) {
            (Some(r), Some(&NV_BOX_KIND_BOX)) if r.is_finite() => [r.width.max(0.0), r.height.max(0.0)],
            _ => [0.0; 2],
        }
    }

    /// Emits every published override once (active slots first, then exit holds, scroll-driven
    /// values, and held keyframe poses of idle slots) and clears active slots' start deferral.
    pub(super) fn for_each_override(&mut self, mut emit: impl FnMut(NodePublishOverride)) {
        self.publish_dirty = false;
        for i in 0..self.active_slots.len() {
            let idx = self.active_slots[i];
            let size = self.box_size(idx);
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                if let Some(ov) = state.compose_override(size) {
                    emit(ov);
                }
                state.clear_just_started();
            }
        }
        for lists in 0..3 {
            let list = match lists {
                0 => &self.exit_hold_slots,
                1 => &self.scroll_driven_slots,
                _ => &self.keyframe_slots,
            };
            for &idx in list {
                let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
                    continue;
                };
                // Emit each idle slot from the first list that holds it.
                let earlier = state.in_active_list
                    || (lists > 0 && state.in_exit_hold_list)
                    || (lists > 1 && state.in_scroll_driven_list);
                if !earlier && let Some(ov) = state.compose_override(self.box_size(idx)) {
                    emit(ov);
                }
            }
        }
    }
}
