//! Zero-allocation C-ABI entry points for [`DeclarativeMotionTickHook`] (`on_commit_view`,
//! `tick_detached`, `collect_publish_overrides_c`; post-layout `on_layout_view` lives in
//! `layout.rs`).

use core::ffi::c_void;

use nativeview_abi::{
    NvCommitView, NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvPublishOverride,
    NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};
use nativeview_engine::{NodePublishOverride, TickDemand};

use super::source::CommitViewSource;
use super::{CommitChangeSlices, DeclarativeMotionTickHook};

impl DeclarativeMotionTickHook {
    /// C-ABI `on_commit` entry point backed by [`NvCommitView`] (0-alloc once warm).
    ///
    /// # Safety
    /// All non-null pointers inside `view` must be valid for the duration of this call.
    pub(crate) unsafe fn on_commit_view(&mut self, view: &NvCommitView) -> TickDemand {
        // SAFETY: Caller guarantees all non-null pointers inside `view` are valid for this call.
        let src = unsafe { CommitViewSource::new(view) };
        let delta = CommitChangeSlices {
            created: src.created(),
            touched: src.touched(),
            removed: src.removed(),
            motion_detached: src.motion_detached(),
            transform_detached: src.transform_detached(),
            typography_detached: src.typography_detached(),
            responsive_detached: src.responsive_detached(),
        };
        self.sync_commit_changes(&src, delta)
    }

    /// C-ABI `tick` entry point: advances active animation slots without needing a `NodeStore`.
    pub(crate) fn tick_detached(&mut self, dt_s: f32) -> TickDemand {
        self.step_active_slots(dt_s, |_| true)
    }

    /// C-ABI `collect_publish_overrides` entry point emitting directly to the runtime's sinks.
    ///
    /// # Safety
    /// `emit_override` and `emit_settled` must be valid callbacks accepting `sink_ctx`.
    pub(crate) unsafe fn collect_publish_overrides_c(
        &mut self,
        sink_ctx: *mut c_void,
        emit_override: NvEmitPublishOverrideFn,
        emit_settled: NvEmitSettledOverrideFn,
    ) {
        self.publish_dirty = false;
        let emit_one = |ov: NodePublishOverride| {
            let raw = NvPublishOverride {
                node_id: ov.node,
                mask: u32::from(ov.mask),
                background: ov.background.to_u32(),
                border_color: ov.border_color.to_u32(),
                border_radius: ov.border_radius,
                opacity: ov.opacity,
                text_color: ov.text_color.to_u32(),
                translate_x: ov.transform.translate_x,
                translate_y: ov.transform.translate_y,
                scale_x: ov.transform.scale_x,
                scale_y: ov.transform.scale_y,
                rotate_deg: ov.transform.rotate_deg,
                origin_x: ov.transform.origin_x,
                origin_y: ov.transform.origin_y,
                rect_x: ov.rect.x,
                rect_y: ov.rect.y,
                rect_width: ov.rect.width,
                rect_height: ov.rect.height,
                _reserved0: 0,
                _reserved1: 0,
            };
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_override(sink_ctx, &raw const raw) };
        };
        for &idx in &self.active_slots {
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                && let Some(ov) = state.build_publish_override_and_clear_just_started()
            {
                emit_one(ov);
            }
        }
        for &idx in &self.exit_hold_slots {
            if let Some(state) = self.slots.get(idx).and_then(Option::as_ref)
                && !state.in_active_list
                && let Some(mut ov) = state.exit_hold
            {
                state.apply_scroll_override_to(&mut ov);
                emit_one(ov);
            }
        }
        for &idx in &self.scroll_driven_slots {
            if let Some(state) = self.slots.get(idx).and_then(Option::as_ref)
                && !state.in_active_list
                && !state.in_exit_hold_list
                && let Some(ov) = state.build_scroll_publish_override()
            {
                emit_one(ov);
            }
        }
        for id in self.settled_visual.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_VISUAL) };
        }
        for id in self.settled_transform.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_TRANSFORM) };
        }
        for id in self.settled_typography.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_TYPOGRAPHY) };
        }
        for id in self.settled_rect.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_RECT) };
        }
    }
}
