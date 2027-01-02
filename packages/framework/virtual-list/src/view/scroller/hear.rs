//! What a virtual list hears of its scroll container: where it is, where it goes next, and that it rests.

use std::cell::{Cell, OnceCell};
use std::rc::{Rc, Weak};

use nativeview_view::{FrameJob, FrameJobHandle, FrameShare, FrameStep, MountCx, Node, register_frame_job};

use crate::anchor::UserScrollState;
use crate::view::controller::VirtualListController;
use crate::view::grid2d::VirtualGrid2DController;
use crate::view::sliver::SliverController;

/// How long a scroll container has to rest before its scroll counts as over. Not every browser
/// reports the end of a scroll that snaps to nothing.
pub(crate) const SETTLE_MS: u32 = 150;

/// The controllers, as far as scrolling is the same for all of them.
pub(crate) trait Scrolls: Copy + 'static {
    fn user_scroll_state(self) -> UserScrollState;
    fn set_user_scroll_state(self, state: UserScrollState);
    fn tick(self, now_ms: u64);
    fn on_prepare_rect(self, x: f32, y: f32, width: f32, height: f32, now_ms: u64);
    fn rest_by(self, timer: RestTimer);
}

macro_rules! scrolls {
    ($($ctrl:ty),*) => {$(
        impl Scrolls for $ctrl {
            fn user_scroll_state(self) -> UserScrollState {
                <$ctrl>::user_scroll_state(self)
            }
            fn set_user_scroll_state(self, state: UserScrollState) {
                <$ctrl>::set_user_scroll_state(self, state);
            }
            fn tick(self, now_ms: u64) {
                <$ctrl>::tick(self, now_ms);
            }
            fn on_prepare_rect(self, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
                <$ctrl>::on_prepare_rect(self, x, y, width, height, now_ms);
            }
            fn rest_by(self, timer: RestTimer) {
                <$ctrl>::rest_by(self, timer);
            }
        }
    )*};
}
scrolls!(VirtualListController, VirtualGrid2DController, SliverController);

struct RestHandle {
    job: OnceCell<FrameJobHandle>,
    was_held: Cell<bool>,
}

/// Ends the scroll of a list once nothing scrolls it any more. Whatever makes a list show more than it has to while it is
/// scrolled starts this, so that the list always gets back to what is in view.
#[derive(Clone, Default)]
pub(crate) struct RestTimer(Option<Rc<RestHandle>>);

impl RestTimer {
    /// Starts the wait for [`SETTLE_MS`], or starts it again.
    pub(crate) fn start(&self) {
        if let Some(state) = &self.0
            && let Some(job) = state.job.get()
        {
            state.was_held.set(false);
            job.request_after(SETTLE_MS);
        }
    }
}

struct Rest<C> {
    ctrl: C,
    handle: Weak<RestHandle>,
}

impl<C: Scrolls> FrameJob for Rest<C> {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: nativeview_abi::DurationUs(u64::MAX), max_steps: 1 }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        let state = self.ctrl.user_scroll_state();
        if let Some(handle) = self.handle.upgrade() {
            // A finger that rests on the content has not let go, and a scrubber says itself when it
            // has. Keep the timer armed while held so a later move to `Flinging` without another
            // scroll event still settles after a full window.
            if matches!(state, UserScrollState::Dragging | UserScrollState::Scrubbing) {
                handle.was_held.set(true);
                if let Some(job) = handle.job.get() {
                    job.request_after(SETTLE_MS);
                }
                return FrameStep::Done;
            }
            if state == UserScrollState::Flinging && handle.was_held.replace(false) {
                if let Some(job) = handle.job.get() {
                    job.request_after(SETTLE_MS);
                }
                return FrameStep::Done;
            }
            handle.was_held.set(false);
        } else if matches!(state, UserScrollState::Dragging | UserScrollState::Scrubbing) {
            return FrameStep::Done;
        }
        self.ctrl.set_user_scroll_state(UserScrollState::Idle);
        FrameStep::Done
    }
}

/// Tells `ctrl` what happens to its container. `scrolled` gets each place, as `(x, y, now_ms)`.
pub(crate) fn hears_scroll(node: Node, ctrl: impl Scrolls, scrolled: impl Fn(f64, f64, u64) + 'static) -> Node {
    let handle = Rc::new(RestHandle { job: OnceCell::new(), was_held: Cell::new(false) });
    let timer = register_frame_job(Rest { ctrl, handle: Rc::downgrade(&handle) }).map(|job| {
        let _ = handle.job.set(job);
        handle
    });
    ctrl.rest_by(RestTimer(timer));
    node.on_scroll(move |cx| {
        let ev = cx.event();
        scrolled(f64::from(ev.x()), f64::from(ev.y()), ev.timestamp().0 / 1_000);
    })
    .on_scroll_prepare(move |cx| {
        let ev = cx.event();
        ctrl.on_prepare_rect(ev.x(), ev.y(), ev.width(), ev.height(), ev.timestamp().0 / 1_000);
    })
    .on_scroll_snap(move |cx| {
        if ctrl.user_scroll_state() != UserScrollState::Scrubbing {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        }
        ctrl.tick(cx.event().timestamp().0 / 1_000);
    })
}
