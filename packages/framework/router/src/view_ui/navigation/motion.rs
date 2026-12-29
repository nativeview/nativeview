//! Pointer capture, geometry changes and frame scheduling for continuous page motion.

use nativeview_abi::{InteractionEvent, NV_POINTER_ID_ALL, ValidatedEvent};
use nativeview_interop::traits::{Locale, ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_view::{EventCx, FrameLoop, Node, use_frame_loop};

use crate::{EdgeSwipeConfig, PageSwipe};

#[derive(Clone, Copy)]
pub(super) struct Motion {
    state: LocalSignal<PageSwipe>,
    clock: LocalSignal<FrameLoop>,
    config: Memo<EdgeSwipeConfig>,
    count: usize,
}

type Pointer<'a, 'e> = EventCx<'a, ValidatedEvent<'e>>;

/// Core hosts implicitly capture touch/pen to the hit node before dispatching
/// Down. Only that original implicit capture may be released here. A mouse
/// capture, a declarative capture owner, or a request by a child takes priority.
fn captured_elsewhere(cx: &Pointer<'_, '_>) -> bool {
    use nativeview_tables::tables::{Interaction, PointerCaptureMode};

    let owner = cx.current_target();
    let hit = cx.target();
    if hit == owner || cx.has_pointer_capture(owner) {
        return false;
    }
    let implicit = cx.event().is_capture()
        && cx.event().interaction() == Some(InteractionEvent::PointerDown)
        && cx
            .pointer_key()
            .is_some_and(|key| key.kind.captures_implicitly());
    if cx.event().is_capture() && !implicit {
        return true;
    }

    let mut node = hit;
    while node != owner {
        // Explicit re-capture of the hit by its own Down handler looks
        // identical to implicit capture in the view's pending-target mirror.
        // Leave those controls alone rather than stealing their drags.
        if cx.has_pointer_capture(node)
            && (!implicit
                || node != hit
                || cx.store().try_row::<Interaction>(node).is_some_and(|row| {
                    row.capture_mode() == PointerCaptureMode::OnPrimaryDown
                        || row.listeners().contains(InteractionEvent::PointerDown)
                }))
        {
            return true;
        }
        let Some(parent) = cx.store().parent(node) else {
            break;
        };
        if parent == node {
            break;
        }
        node = parent;
    }
    false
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

    fn cancel(self, cx: &mut Pointer<'_, '_>) {
        let Some(mut s) = self.read() else { return };
        let captured = s.dragging();
        if s.cancel(cx.event().pointer_id()) {
            if captured && cx.event().interaction() != Some(InteractionEvent::LostPointerCapture) {
                cx.release_pointer_capture(cx.current_target());
            }
            let _ = self.state.try_set(s);
            self.resume();
        }
    }

    pub fn bind(
        self,
        node: Node,
        span: impl Fn(f32) -> Option<f32> + 'static,
        select: impl Fn(usize) -> usize + 'static,
        bounded: bool,
    ) -> Node {
        let buttons = std::rc::Rc::new(std::cell::Cell::new(false));
        let pressed = buttons.clone();
        let state = self.state;
        node.on_pointer(InteractionEvent::PointerDown, move |cx| {
            let e = *cx.event();
            if e.pointer_button() != 0 || e.pointer_id() == NV_POINTER_ID_ALL {
                return;
            }
            let Some(mut s) = self.read() else { return };
            if s.owns(e.pointer_id()) {
                self.cancel(cx);
                let Some(fresh) = self.read() else { return };
                s = fresh;
            }
            if captured_elsewhere(cx) {
                return;
            }
            let Some(width) = span(e.x()) else {
                // A plain page may hit the pager itself. Yield its implicit
                // capture too when the enclosing drawer reserved this edge.
                if !bounded
                    && cx.target() == cx.current_target()
                    && e.is_capture()
                    && cx
                        .pointer_key()
                        .is_some_and(|key| key.kind.captures_implicitly())
                {
                    cx.release_pointer_capture(cx.target());
                }
                return;
            };
            if s.begin(e.pointer_id(), e.x(), e.y(), width, e.timestamp().0) {
                // Captured Move and Up go only to the owner (NO_BUBBLE). Let
                // the core resume hit testing until horizontal slop is crossed,
                // so a tap or a vertical scroll can still win the arena.
                if e.is_capture()
                    && cx.target() != cx.current_target()
                    && cx.has_pointer_capture(cx.target())
                {
                    cx.release_pointer_capture(cx.target());
                }
                pressed.set(e.pointer_buttons() != 0);
                if !bounded {
                    cx.stop_propagation();
                }
                let _ = self.clock.try_with_untracked(FrameLoop::stop);
                let _ = state.try_set(s);
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let e = *cx.event();
            let Some(mut s) = self.read().filter(|s| s.owns(e.pointer_id())) else {
                return;
            };
            let captured = s.dragging();
            if (buttons.get() && e.pointer_buttons() == 0)
                || captured_elsewhere(cx)
                || (bounded && !captured && s.outward(e.x()))
            {
                self.cancel(cx);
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
            let Some(mut s) = self.read().filter(|s| s.owns(e.pointer_id())) else {
                return;
            };
            if captured_elsewhere(cx) {
                self.cancel(cx);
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
        .on_pointer(InteractionEvent::PointerCancel, move |cx| self.cancel(cx))
        .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
            // The previous owner's loss bubbles during a transfer from an
            // implicitly captured touch. Only our own loss ends this drag.
            if cx.target() == cx.current_target() || cx.event().pointer_id() == NV_POINTER_ID_ALL {
                self.cancel(cx);
            }
        })
    }
}
