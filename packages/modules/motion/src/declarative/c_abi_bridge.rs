//! Zero-allocation C-ABI entry points for [`DeclarativeMotionTickHook`] (`on_commit_view`,
//! `tick_detached`, `collect_publish_overrides_c`; post-layout `on_layout_view` lives in
//! `layout.rs`).

use core::ffi::c_void;

use nativeview_abi::{
    NvCommitView, NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvPublishOverride,
    NvScrollContainer, NvScrollOffset, NV_SETTLED_RECT, NV_SETTLED_TRANSFORM,
    NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};
use nativeview_engine::{FrameTickHook, NodePublishOverride, TickDemand};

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
        self.sync_commit_changes(&src, delta);
        self.projection_commit_cached(&src, src.created(), src.touched(), src.transform_detached(), src.removed());
        if self.projection.tracked_len() > 0 || src.created().iter().any(|&id| crate::projection::ProjectionSource::projection(&src, id).is_some()) {
            src.copy_parents_into(self.tree.parents_mut());
        }
        self.projection_commit(&src, src.created(), src.touched(), src.removed(), src.motion_detached());
        self.projection_replay_cached_layout(src.created());
        if !self.scroll_driven_slots.is_empty() {
            src.copy_parents_into(&mut self.cached_parents);
            self.refresh_all_scroll_specs(&src);
        }
        // Commit views carry no "resources redefined" list: re-read keyframe words (0 allocs and
        // no state change when they are unchanged).
        self.refresh_all_keyframes(&src);
        FrameTickHook::demand(self)
    }

    /// C-ABI `on_scroll` entry point backed by borrowed `NvScrollOffset` and `NvScrollContainer`
    /// slices (0-alloc once warm).
    ///
    /// # Safety
    /// When `scroll_count > 0`, `scroll_offsets` must be valid for `scroll_count` entries; when
    /// `container_count > 0`, `containers` must be valid for `container_count` entries.
    pub(crate) unsafe fn on_scroll_view(
        &mut self,
        scroll_offsets: *const NvScrollOffset,
        scroll_count: u32,
        containers: *const NvScrollContainer,
        container_count: u32,
    ) -> TickDemand {
        let offsets = if scroll_offsets.is_null() || scroll_count == 0 {
            &[]
        } else {
            // SAFETY: Caller guarantees `scroll_offsets` is valid for `scroll_count` entries.
            unsafe { core::slice::from_raw_parts(scroll_offsets, scroll_count as usize) }
        };
        let conts = if containers.is_null() || container_count == 0 {
            &[]
        } else {
            // SAFETY: Caller guarantees `containers` is valid for `container_count` entries.
            unsafe { core::slice::from_raw_parts(containers, container_count as usize) }
        };
        self.projection_scroll(offsets);
        self.sync_scroll_offsets_cached_parents(offsets, conts).merge(FrameTickHook::demand(self))
    }

    /// C-ABI `tick` entry point: advances active animation slots without needing a `NodeStore`.
    pub(crate) fn tick_detached(&mut self, dt_s: f32) -> TickDemand {
        self.sync_pending_reduced_motion();
        self.projection_tick(dt_s);
        self.step_active_slots(dt_s, |_| true).merge(FrameTickHook::demand(self))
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
        let emit_one = |ov: NodePublishOverride| {
            let raw = NvPublishOverride {
                node_id: ov.node,
                mask: ov.mask,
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
                clip_x: ov.clip_rect.x,
                clip_y: ov.clip_rect.y,
                clip_width: ov.clip_rect.width,
                clip_height: ov.clip_rect.height,
                clip_radius: ov.clip_radius,
                _reserved: 0,
            };
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_override(sink_ctx, &raw const raw) };
        };
        self.for_each_override(emit_one);
        self.drain_projection_settled(|id| {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe {
                emit_settled(sink_ctx, id, NV_SETTLED_VISUAL);
                emit_settled(sink_ctx, id, NV_SETTLED_TRANSFORM);
            }
        });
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
