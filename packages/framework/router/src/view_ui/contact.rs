//! The contact a navigation gesture follows, from the press that arms it to whatever ends it.
//!
//! A gesture sees moves only while no control below it holds the pointer, and it need not see the
//! end at all: the contact lifts elsewhere, a scroll takes it over, a control claims it and keeps
//! the events to itself. Every navigator follows its contact through [`Contact`], so none of them
//! stays armed on one that is gone.

use std::{cell::Cell, rc::Rc};

use nativeview_abi::{InteractionEvent, NV_POINTER_ID_ALL, ValidatedEvent};
use nativeview_engine::tracker::PointerKey;
use nativeview_view::{EventCx, Node};

pub(crate) type Pointer<'a, 'e> = EventCx<'a, ValidatedEvent<'e>>;

/// A gesture that recognizes a drag of one contact.
pub(crate) trait Recognizer: Clone + 'static {
    /// Whether the followed contact drags already. `None` without a contact.
    fn dragging(&self) -> Option<bool>;

    /// Gives the contact up: a drag returns to its last stop.
    fn cancel_contact(&self);
}

/// The contact `gesture` follows. Devices number their pointers independently, so it is known by
/// device and id.
#[derive(Clone)]
pub(crate) struct Contact<G> {
    gesture: G,
    /// The pointer, and whether its press reported a held button.
    pointer: Rc<Cell<(PointerKey, bool)>>,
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
            let (followed, _) = self.pointer.get();
            let replaces = event.is_primary() && (key.kind == followed.kind || !dragging);
            if key != followed && !replaces {
                return false;
            }
            self.gesture.cancel_contact();
        }
        !claimed_elsewhere(cx)
    }

    /// Follows the pointer of this press. Touch and pen capture their hit implicitly, and captured
    /// moves do not bubble. Release that capture, so the gesture sees the moves while a tap or a
    /// scroll can still win.
    pub(crate) fn follow(&self, cx: &mut Pointer<'_, '_>) {
        if let Some(key) = cx.pointer_key() {
            self.pointer.set((key, cx.event().pointer_buttons() != 0));
        }
        let hit = cx.target();
        if hit != cx.current_target() {
            cx.release_pointer_capture(hit);
        }
    }

    /// Whether this event is one of the followed contact.
    pub(crate) fn owns(&self, cx: &Pointer<'_, '_>) -> bool {
        self.gesture.dragging().is_some()
            && (cx.event().pointer_id() == NV_POINTER_ID_ALL
                || cx.pointer_key() == Some(self.pointer.get().0))
    }

    /// Whether this move or release no longer belongs to the gesture: a control claimed the
    /// pointer, or its button was released where no event told of it.
    pub(crate) fn is_lost(&self, cx: &Pointer<'_, '_>) -> bool {
        let event = cx.event();
        let released = event.interaction() == Some(InteractionEvent::PointerMove)
            && event.pointer_buttons() == 0
            && self.pointer.get().1;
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
