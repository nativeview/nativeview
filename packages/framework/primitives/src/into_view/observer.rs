//! Live interaction-state observer and smooth-scroll [`FrameJob`] for [`SurfaceScrollState`].

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, ValidatedEvent};
use nativeview_engine::ext::input::{Disposition, InputInterceptor};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_store::NodeId;
use nativeview_tables::interaction::FocusModality;
use nativeview_view::{FrameJob, FrameRank, FrameShare, FrameStep, MountCx, ViewInputCtx};

use super::state::SurfaceScrollState;

pub(super) struct LiveInteractionObserver {
    pub(super) state: Rc<SurfaceScrollState>,
}

impl InputInterceptor<ViewInputCtx<'_>> for LiveInteractionObserver {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'_>) -> Disposition {
        let Some(kind) = ev.interaction() else {
            return Disposition::PassThrough;
        };
        let (store, node) = (cx.store(), ev.node());
        let parent_of = |n: NodeId| store.parent(n).filter(|&p| p != n);
        let pkey = PointerType::try_from_u8(ev.pointer_type())
            .map_or(PointerKey::MOUSE, |k| PointerKey::new(k, ev.pointer_id()));
        let mut trk = self.state.interaction.borrow_mut();
        match kind {
            InteractionEvent::Focus => {
                let _ = trk.set_focus_with(
                    Some(node),
                    if ev.focus_visible() {
                        FocusModality::Keyboard
                    } else {
                        FocusModality::Pointer
                    },
                    parent_of,
                );
            }
            InteractionEvent::Blur => {
                let _ = trk.blur();
            }
            InteractionEvent::PointerMove | InteractionEvent::PointerEnter
                if pkey.kind.hovers() =>
            {
                let _ = trk.pointer_move_with(pkey, Some(node), parent_of);
            }
            InteractionEvent::PointerLeave if pkey.kind.hovers() => {
                if node == NodeId::ROOT {
                    let _ = trk.pointer_leave_slice();
                } else if trk.hovered() == Some(node) {
                    let _ = trk.pointer_move_with(pkey, parent_of(node), parent_of);
                }
            }
            InteractionEvent::PointerDown if ev.pointer_button() == 0 => {
                let _ = trk.pointer_down_with(
                    pkey,
                    [ev.x(), ev.y()],
                    ev.timestamp(),
                    Some(node),
                    parent_of,
                );
            }
            InteractionEvent::PointerUp if ev.pointer_button() == 0 => {
                let _ = trk.pointer_up_with(pkey, Some(node), parent_of);
            }
            InteractionEvent::PointerCancel => {
                let _ = trk.pointer_cancel(pkey);
            }
            _ => {}
        }
        Disposition::PassThrough
    }
}

pub(super) struct SmoothScrollJob {
    pub(super) state: Rc<SurfaceScrollState>,
}

impl FrameJob for SmoothScrollJob {
    fn rank(&self) -> FrameRank {
        FrameRank::OnScreen
    }

    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: nativeview_abi::DurationUs(1_000),
            max_steps: 1,
        }
    }

    fn step(&self, cx: &mut MountCx<'_>) -> FrameStep {
        if self.state.step_smooth(cx) {
            FrameStep::More
        } else {
            FrameStep::Done
        }
    }
}
