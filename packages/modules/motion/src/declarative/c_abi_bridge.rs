//! [`AppTickHook`] for [`DeclarativeMotionTickHook`]: the hook a native app registers on its
//! surface runtime over the C ABI ([`crate::install_tick_hooks`]), reading committed state
//! through borrowed `NvCommitView`, layout, and scroll slices (0 allocations once warm).

use nativeview_abi::{
    NvCommitView, NvLayoutRect, NvScrollContainer, NvScrollOffset, NV_SETTLED_RECT, NV_SETTLED_TRANSFORM,
    NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};
use nativeview_engine::{
    AppTickHook, CompositorAnimSink, FrameTickHook, PublishOverrideSink, TickDemand, TickHookWaker,
    TickPriority,
};

use super::source::CommitViewSource;
use super::{CommitChangeSlices, DeclarativeMotionTickHook};

impl AppTickHook for DeclarativeMotionTickHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    #[inline]
    fn demand(&self) -> TickDemand {
        FrameTickHook::demand(self)
    }

    unsafe fn on_commit(&mut self, view: &NvCommitView) -> TickDemand {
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
        self.projection_commit(&src, src.created(), src.touched(), src.removed(), src.motion_detached());
        // After the commit, so a projection first attached to a `touched` node also gets parents.
        if self.projection.tracked_len() > 0 {
            src.copy_parents_into(self.tree.parents_mut());
        }
        self.projection_replay_cached_layout(src.created());
        if !self.scroll_driven_slots.is_empty() {
            src.copy_parents_into(&mut self.cached_parents);
            self.refresh_all_scroll_specs(&src);
        }
        // Commit views carry no "resources redefined" list: re-read keyframe words (0 allocs and
        // no state change when they are unchanged).
        self.refresh_all_keyframes(&src);
        let d = FrameTickHook::demand(self);
        self.record_demand(d)
    }

    fn on_layout(&mut self, rects: &[NvLayoutRect], box_kinds: &[u8], flags: u32) -> TickDemand {
        if rects.is_empty() || box_kinds.is_empty() {
            return TickDemand::Idle;
        }
        let demand = self.sync_layout_rects(rects, box_kinds, flags);
        self.cache_scroll_layout(rects, box_kinds);
        self.projection_layout_cached(rects, box_kinds, flags);
        let d = demand.merge(FrameTickHook::demand(self));
        self.record_demand(d)
    }

    fn on_scroll(&mut self, offsets: &[NvScrollOffset], containers: &[NvScrollContainer]) -> TickDemand {
        self.projection_scroll(offsets);
        let d = self
            .sync_scroll_offsets_cached_parents(offsets, containers)
            .merge(FrameTickHook::demand(self));
        self.record_demand(d)
    }

    /// Advances active animation slots without a `NodeStore`.
    fn tick(&mut self, dt_s: f32, _now_ms: u64) -> TickDemand {
        let woken_early = self.shared.has_commands.load(std::sync::atomic::Ordering::Acquire)
            || self.shared.preference().is_reduced() != self.last_applied_reduced;
        self.drain_storeless_commands();
        self.sync_pending_reduced_motion();
        self.projection_tick(dt_s);
        let d = self
            .step_active_slots(dt_s, woken_early, |_| true)
            .merge(FrameTickHook::demand(self));
        self.record_demand(d)
    }

    #[inline]
    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        FrameTickHook::set_reduced_motion(self, reduced)
    }

    #[inline]
    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        FrameTickHook::set_compositor_anim_caps(self, caps)
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        FrameTickHook::has_publish_overrides(self)
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        FrameTickHook::take_publish_dirty(self)
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        self.for_each_override(|ov| out.emit(&ov));
        self.drain_projection_settled(|id| out.settled(id, NV_SETTLED_VISUAL | NV_SETTLED_TRANSFORM));
        let lists = [
            (&mut self.settled_visual, NV_SETTLED_VISUAL),
            (&mut self.settled_transform, NV_SETTLED_TRANSFORM),
            (&mut self.settled_typography, NV_SETTLED_TYPOGRAPHY),
            (&mut self.settled_rect, NV_SETTLED_RECT),
        ];
        for (list, mask) in lists {
            for id in list.drain(..) {
                out.settled(id, mask);
            }
        }
    }

    fn collect_compositor_animations(&mut self, out: &mut CompositorAnimSink<'_>) {
        self.for_each_compositor_animation(|anim, kfs| out.emit(anim, kfs));
    }

    #[inline]
    fn on_scene_reset(&mut self) {
        FrameTickHook::on_scene_reset(self);
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.handle().bind_waker(waker);
    }
}
