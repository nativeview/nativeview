//! The finger that holds a scroller, until it lifts or something else takes it.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_view::{ContactFollower, Node, PointerContact};

#[derive(Clone)]
struct Touch<F> {
    is_down: Rc<Cell<bool>>,
    /// Told whenever `is_down` changes.
    hold: F,
}

impl<F: Fn(bool) + Clone + 'static> Touch<F> {
    fn set(&self, is_down: bool) {
        if self.is_down.replace(is_down) != is_down {
            (self.hold)(is_down);
        }
    }
}

impl<F: Fn(bool) + Clone + 'static> ContactFollower for Touch<F> {
    /// The host scrolls, so this never claims the contact for itself.
    fn dragging(&self) -> Option<bool> {
        self.is_down.get().then_some(false)
    }

    fn cancel_contact(&self) {
        self.set(false);
    }
}

/// Tells `hold` when a finger or a mouse button goes down in `scroller`, and when it lets go of it: it lifts, the host
/// scrolls with it, or a row takes it for a swipe of its own.
pub(crate) fn held_by_touch(scroller: Node, hold: impl Fn(bool) + Clone + 'static) -> Node {
    let touch = Touch { is_down: Rc::default(), hold };
    let contact = PointerContact::new(touch.clone());
    let (pressed, press, lifted) = (touch.clone(), contact.clone(), contact.clone());
    let scroller = scroller
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if press.accepts(cx) {
                pressed.set(true);
                press.follow(cx, 0.0);
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if cx.event().pointer_button() == 0 && lifted.owns(cx) {
                touch.cancel_contact();
            }
        });
    contact.watch(scroller)
}
