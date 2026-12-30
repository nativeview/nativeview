//! The contact a navigation gesture follows, from the press that arms it to whatever ends it.
//!
//! A gesture sees moves only while no control below it holds the pointer, and it need not see the
//! end at all: the contact lifts elsewhere, a scroll takes it over, a control claims it and keeps
//! the events to itself. Every navigator follows its contact through [`Contact`], so none of them
//! stays armed on one that is gone.

use std::{cell::Cell, rc::Rc};

use nativeview_abi::{InteractionEvent, NV_POINTER_ID_ALL, ValidatedEvent};
use nativeview_engine::tracker::PointerKey;
use nativeview_view::{EventCx, Node, PostDispatchHookId, on_dispatch_batch_end};

pub(crate) type Pointer<'a, 'e> = EventCx<'a, ValidatedEvent<'e>>;

/// A gesture that recognizes a drag of one contact.
pub(crate) trait Recognizer: Clone + 'static {
    /// Whether the followed contact drags already. `None` without a contact.
    fn dragging(&self) -> Option<bool>;

    /// Gives the contact up: a drag returns to its last stop.
    fn cancel_contact(&self);
}

#[derive(Clone, Copy, Default)]
struct Press {
    key: PointerKey,
    held: bool,
    start: (f32, f32),
    slop: f32,
    claim_hook: Option<PostDispatchHookId>,
}

/// The contact `gesture` follows. Devices number their pointers independently, so it is known by
/// device and id.
#[derive(Clone)]
pub(crate) struct Contact<G> {
    gesture: G,
    pointer: Rc<Cell<Press>>,
}

impl<G: Recognizer> Contact<G> {
    pub(crate) fn new(gesture: G) -> Self {
        Self {
            gesture,
            pointer: Rc::default(),
        }
    }

    /// Whether this press may arm the gesture. A press that proves the followed contact over
    /// (its end was lost) gives that one up first.
    pub(crate) fn accepts(&self, cx: &Pointer<'_, '_>) -> bool {
        let event = cx.event();
        let Some(key) = cx
            .pointer_key()
            .filter(|key| key.id != NV_POINTER_ID_ALL && event.pointer_button() == 0)
        else {
            return false;
        };
        if let Some(dragging) = self.gesture.dragging() {
            // A device has one primary contact at a time, so a new one ends the old one. Another
            // device may take a press that is still undecided, never a drag.
            let followed = self.pointer.get().key;
            let replaces = event.is_primary() && (key.kind == followed.kind || !dragging);
            if key != followed && !replaces {
                return false;
            }
            self.gesture.cancel_contact();
        }
        !claimed_elsewhere(cx)
    }

    /// Implicit capture keeps the press on its hit. Its moves bubble until someone claims it.
    /// Snapshot the host threshold on down, just as the scroll arena does.
    pub(crate) fn follow(&self, cx: &mut Pointer<'_, '_>, drag_slop: f32) {
        if let Some(key) = cx.pointer_key() {
            let event = cx.event();
            let slop = if key.kind.captures_implicitly() {
                cx.touch_slop_dp().max(drag_slop)
            } else {
                drag_slop.max(0.)
            };
            let claim_hook = self.pointer.get().claim_hook;
            self.pointer.set(Press {
                key,
                held: event.pointer_buttons() != 0,
                start: (event.x(), event.y()),
                slop,
                claim_hook,
            });
            if let Some(hook) = claim_hook {
                cx.watch_pointer_claim(hook);
            }
        }
    }

    /// The scroll arena gets first refusal. Once dragging, track even a reversal to the origin.
    pub(crate) fn accepts_move(&self, cx: &mut Pointer<'_, '_>) -> bool {
        if !self.owns(cx) {
            return false;
        }
        if self.is_lost(cx) {
            self.give_up(cx);
            return false;
        }
        let Press { start: (x, y), slop, .. } = self.pointer.get();
        self.gesture.dragging() == Some(true)
            || (cx.event().x() - x).abs().max((cx.event().y() - y).abs()) > slop
    }

    /// Whether this event is one of the followed contact.
    pub(crate) fn owns(&self, cx: &Pointer<'_, '_>) -> bool {
        self.gesture.dragging().is_some()
            && (cx.event().pointer_id() == NV_POINTER_ID_ALL
                || cx.pointer_key() == Some(self.pointer.get().key))
    }

    /// Whether this move or release no longer belongs to the gesture: a control claimed the
    /// pointer, or its button was released where no event told of it.
    pub(crate) fn is_lost(&self, cx: &Pointer<'_, '_>) -> bool {
        let event = cx.event();
        let released = event.interaction() == Some(InteractionEvent::PointerMove)
            && event.pointer_buttons() == 0
            && self.pointer.get().held;
        released || claimed_elsewhere(cx)
    }

    /// Gives the contact up, together with the capture a drag holds.
    pub(crate) fn give_up(&self, cx: &mut Pointer<'_, '_>) {
        cx.release_pointer_capture(cx.current_target());
        self.gesture.cancel_contact();
    }

    /// Gives the contact up on every event that ends it other than its release on `node`.
    pub(crate) fn watch(self, node: Node) -> Node {
        use InteractionEvent::{
            GotPointerCapture, LostPointerCapture, PointerCancel, PointerLeave,
        };
        // A child can stop propagation and promote its implicit capture in place. There
        // is no target change to announce with GotPointerCapture in that case.
        let pointer = self.pointer.clone();
        let gesture = self.gesture.clone();
        let node = node.with(on_dispatch_batch_end(
            move |claim_hook| pointer.set(Press { claim_hook, ..pointer.get() }),
            move || {
                if gesture.dragging() == Some(false) {
                    gesture.cancel_contact();
                }
            },
        ));
        [PointerCancel, LostPointerCapture, GotPointerCapture, PointerLeave]
            .into_iter()
            .fold(node, |node, kind| {
                let contact = self.clone();
                node.on_pointer(kind, move |cx| {
                    if contact.owns(cx) && contact.is_ended_by(kind, cx) {
                        contact.give_up(cx);
                    }
                })
            })
    }

    fn is_ended_by(&self, kind: InteractionEvent, cx: &Pointer<'_, '_>) -> bool {
        let dragging = self.gesture.dragging() == Some(true);
        match kind {
            // A control below claimed the pointer and kept the move that did it to itself.
            InteractionEvent::GotPointerCapture => claimed_elsewhere(cx),
            // Implicit captures end here all the time. Only the capture of a drag matters.
            InteractionEvent::LostPointerCapture => {
                dragging
                    && (cx.target() == cx.current_target()
                        || cx.event().pointer_id() == NV_POINTER_ID_ALL)
            }
            // A touch leaves where it was pressed when it lifts anywhere, a mouse or pen when it
            // moves out. A drag goes on outside.
            InteractionEvent::PointerLeave => !dragging,
            _ => true,
        }
    }
}

/// Whether another node claimed the pointer, even earlier in this same dispatch. The implicit
/// capture of a touch or pen is no claim.
fn claimed_elsewhere(cx: &Pointer<'_, '_>) -> bool {
    cx.explicit_pointer_capture_target()
        .is_some_and(|owner| owner != cx.current_target())
}
