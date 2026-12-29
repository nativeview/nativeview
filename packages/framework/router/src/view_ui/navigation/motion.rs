//! Pointer capture, geometry changes and frame scheduling for continuous page motion.

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{Locale, ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, Memo, create_effect};
use nativeview_view::{FrameLoop, Node, use_frame_loop};

use crate::{EdgeSwipeConfig, PageSwipe};

#[derive(Clone, Copy)]
pub(super) struct Motion {
    state: LocalSignal<PageSwipe>,
    clock: LocalSignal<FrameLoop>,
    config: Memo<EdgeSwipeConfig>,
    count: usize,
}

impl Motion {
    /// Let the OS keep vertical scrolling and pinch zoom. Horizontal pans must reach the
    /// recognizer through PointerUp instead of becoming a browser pan and PointerCancel.
    pub fn touch_action(enabled: bool) -> nativeview_tables::TouchAction {
        use nativeview_tables::TouchAction;
        if enabled {
            TouchAction::PAN_Y.union(TouchAction::PINCH_ZOOM)
        } else {
            TouchAction::AUTO
        }
    }

    pub fn new(count: usize, active: usize, options: EdgeSwipeConfig, reverse: bool) -> Self {
        let config = Memo::new(move || {
            options
                .rtl((options.rtl || use_trait::<Locale>().is_rtl()) ^ reverse)
                .reduced_motion(options.reduced_motion || use_trait::<ReducedMotion>())
        });
        let state = LocalSignal::new(PageSwipe::new(count, active, config.peek()));
        let clock = LocalSignal::new(use_frame_loop(move |dt| {
            state.try_write(|swipe| swipe.advance(dt)).unwrap_or(false)
        }));
        let motion = Self {
            state,
            clock,
            config,
            count,
        };
        create_effect(move || {
            let config = config.get();
            let current = state.peek();
            if current.config() != config {
                motion.reset(current.target());
            }
        });
        motion
    }

    pub fn reset(self, index: usize) {
        let _ = self.clock.try_with_untracked(FrameLoop::stop);
        let _ = self
            .state
            .try_set(PageSwipe::new(self.count, index, self.config.peek()));
    }

    pub fn options(self) -> EdgeSwipeConfig {
        self.config.peek()
    }

    pub fn rtl(self) -> bool {
        self.config.try_with(|c| c.rtl).unwrap_or(false)
    }

    pub fn progress(self) -> f32 {
        self.state.try_with(PageSwipe::progress).unwrap_or_default()
    }

    pub fn position(self) -> f32 {
        self.state.try_with(PageSwipe::position).unwrap_or_default()
    }

    pub fn settle(self, target: usize) {
        if self.state.try_write(|s| s.settle_to(target)).is_ok() {
            self.resume();
        }
    }

    fn resume(self) {
        if let Ok(true) = self
            .state
            .try_with_untracked(|s| s.position() != s.target() as f32)
        {
            let _ = self.clock.try_with_untracked(FrameLoop::start);
        }
    }

    pub fn bind(
        self,
        node: Node,
        span: impl Fn(f32) -> Option<f32> + 'static,
        select: impl Fn(usize) -> usize + 'static,
    ) -> Node {
        let state = self.state;
        node.on_pointer(InteractionEvent::PointerDown, move |cx| {
            let e = cx.event();
            let Some(width) = span(e.x()) else { return };
            let mut s = state.peek();
            if s.begin(e.pointer_id(), e.x(), e.y(), width, e.timestamp().0) {
                // Only one container arms for this sequence. Otherwise a child capturing
                // PointerUp would leave an ancestor permanently waiting on the old finger.
                cx.stop_propagation();
                self.clock.with_untracked(FrameLoop::stop);
                state.set(s);
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let e = cx.event();
            let mut s = state.peek();
            if !s.owns(e.pointer_id()) {
                return;
            }
            let captured = s.dragging();
            if s.drag(e.pointer_id(), e.x(), e.y(), e.timestamp().0) {
                if !captured {
                    cx.set_pointer_capture(cx.current_target());
                }
                cx.stop_propagation();
                cx.prevent_default();
                state.set(s);
            } else if !s.owns(e.pointer_id()) {
                state.set(s);
                self.resume();
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            let e = cx.event();
            let mut s = state.peek();
            if !s.owns(e.pointer_id()) {
                return;
            }
            let captured = s.dragging();
            let proposed = s.release(e.pointer_id(), e.x(), e.y(), e.timestamp().0);
            if captured {
                cx.release_pointer_capture(cx.current_target());
                cx.prevent_default();
                cx.stop_propagation();
            }
            if let Some(next) = proposed {
                let accepted = select(next);
                if accepted != next {
                    s.settle_to(accepted);
                }
            }
            let _ = state.try_set(s);
            self.resume();
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            let mut s = state.peek();
            let captured = s.dragging();
            if s.cancel(cx.event().pointer_id()) {
                if captured {
                    cx.release_pointer_capture(cx.current_target());
                }
                state.set(s);
                self.resume();
            }
        })
    }
}
