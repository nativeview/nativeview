//! Pointer capture, geometry changes and frame scheduling for continuous page motion.

use nativeview_abi::{InteractionEvent, NV_POINTER_ID_ALL};
use nativeview_interop::traits::{Locale, ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_view::{ContactFollower, FrameLoop, Node, PointerContact, use_frame_loop};

use crate::{EdgeSwipeConfig, PageSwipe};

#[derive(Clone, Copy)]
pub(super) struct Motion {
    state: LocalSignal<PageSwipe>,
    clock: LocalSignal<FrameLoop>,
    config: Memo<EdgeSwipeConfig>,
    count: usize,
}

impl ContactFollower for Motion {
    fn dragging(&self) -> Option<bool> {
        self.read()?.contact_drags()
    }

    fn cancel_contact(&self) {
        let cancelled = self.state.try_write(|s| s.cancel(NV_POINTER_ID_ALL));
        if cancelled.unwrap_or(false) {
            self.resume();
        }
    }
}

impl Motion {
    /// Let the OS keep vertical scrolling and pinch zoom.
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
            if let Ok(config) = config.try_read()
                && let Some(s) = motion.read()
                && s.config() != config
            {
                motion.reset(s.target());
            }
        });
        motion
    }

    fn read(self) -> Option<PageSwipe> {
        self.state.try_with_untracked(|&s| s).ok()
    }

    pub fn reset(self, index: usize) {
        let Some(config) = self.options() else { return };
        let _ = self.clock.try_with_untracked(FrameLoop::stop);
        let _ = self
            .state
            .try_set(PageSwipe::new(self.count, index, config));
    }

    pub fn options(self) -> Option<EdgeSwipeConfig> {
        untrack(|| self.config.try_read()).ok()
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
        if let Some(s) = self.read()
            && s.position() != s.target() as f32
        {
            let _ = self.clock.try_with_untracked(FrameLoop::start);
        }
    }

    pub fn bind(
        self,
        node: Node,
        span: impl Fn(f32) -> Option<f32> + 'static,
        select: impl Fn(usize) -> usize + 'static,
        bounded: bool,
    ) -> Node {
        let state = self.state;
        let contact = PointerContact::new(self);
        let (press, moved, lifted) = (contact.clone(), contact.clone(), contact.clone());
        let node = node
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                if !press.accepts(cx) {
                    return;
                }
                let e = *cx.event();
                let (Some(mut s), Some(width)) = (self.read(), span(e.x())) else {
                    return;
                };
                if s.begin(e.pointer_id(), e.x(), e.y(), width, e.timestamp().0) {
                    // A closed panel takes presses at its edge only. There, the swipe of a row waits for it.
                    if bounded && s.position() == 0. {
                        press.follow_first(cx, s.config().drag_slop);
                    } else {
                        press.follow(cx, s.config().drag_slop);
                    }
                    if !bounded {
                        cx.stop_propagation();
                    }
                    let _ = self.clock.try_with_untracked(FrameLoop::stop);
                    let _ = state.try_set(s);
                }
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                let e = *cx.event();
                let Some(mut s) = self.read().filter(|_| moved.accepts_move(cx)) else {
                    return;
                };
                let captured = s.dragging();
                if bounded && !captured && s.outward(e.x()) {
                    moved.give_up(cx);
                    return;
                }
                if s.drag(e.pointer_id(), e.x(), e.y(), e.timestamp().0) {
                    if !captured {
                        cx.set_pointer_capture(cx.current_target());
                    }
                    cx.stop_propagation();
                    cx.prevent_default();
                    let _ = state.try_set(s);
                } else if !s.owns(e.pointer_id()) {
                    let _ = state.try_set(s);
                    self.resume();
                }
            })
            .on_pointer(InteractionEvent::PointerUp, move |cx| {
                let e = *cx.event();
                if e.pointer_button() != 0 {
                    return;
                }
                let Some(mut s) = self.read().filter(|_| lifted.owns(cx)) else {
                    return;
                };
                if lifted.is_lost(cx) {
                    lifted.give_up(cx);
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
            });
        contact.watch(node)
    }
}
