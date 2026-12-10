//! Publish-time override composition for [`DeclarativeMotionTickHook`]: every node that animates,
//! holds an exit pose, follows a scroll timeline, holds a keyframe pose, or has a layout
//! projection pose is emitted exactly once per publish with its full composed override.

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
                let ov = state.compose_override(size);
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
                if !earlier && let Some(mut ov) = state.compose_override(self.box_size(idx)) {
                    self.patch_projection(&mut ov);
                    emit(ov);
                }
            }
        }
        self.emit_projection(emit);
    }
}
