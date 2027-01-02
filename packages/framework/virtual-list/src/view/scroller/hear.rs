//! What a virtual list hears of its scroll container: where it is, where it goes next, and that it rests.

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

    /// A finger that rests on the content has not let go, and a scrubber says itself when it has.
    fn rest(self) {
        if !matches!(self.user_scroll_state(), UserScrollState::Dragging | UserScrollState::Scrubbing) {
            self.set_user_scroll_state(UserScrollState::Idle);
        }
    }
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

/// Ends the scroll of a list once nothing scrolls it any more. Whatever makes a list show more than it has to while it is
/// scrolled starts this, so that the list always gets back to what is in view.
#[derive(Clone, Default)]
pub(crate) struct RestTimer(Option<FrameJobHandle>);

impl RestTimer {
    /// Starts the wait for [`SETTLE_MS`], or starts it again.
    pub(crate) fn start(&self) {
        if let Some(job) = &self.0 {
            job.request_after(SETTLE_MS);
        }
    }
}

struct Rest<C>(C);

impl<C: Scrolls> FrameJob for Rest<C> {
    fn share(&self) -> FrameShare {
        FrameShare { budget_us: nativeview_abi::DurationUs(u64::MAX), max_steps: 1 }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.0.rest();
        FrameStep::Done
    }
}

/// Tells `ctrl` what happens to its container. `scrolled` gets each place, as `(x, y, now_ms)`.
pub(crate) fn hears_scroll(node: Node, ctrl: impl Scrolls, scrolled: impl Fn(f64, f64, u64) + 'static) -> Node {
    ctrl.rest_by(RestTimer(register_frame_job(Rest(ctrl))));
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
