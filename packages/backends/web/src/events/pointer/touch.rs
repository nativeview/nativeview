//! A touch sequence keeps its original DOM target, even after pointer capture moves
//! to another node. Keep the non-passive listener with that target through unmount.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{NodeId, hash::HashMap};
use nativeview_engine::tracker::MAX_ACTIVE_POINTERS;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, Event, TouchEvent};

use super::SharedCaptures;
use crate::events::{DomListenerGuard, ListenedNodes, hooks::ElementGuards};

type Guard = Rc<DomListenerGuard>;

struct Contact {
    pointer: i32,
    origin: Element,
    guard: Guard,
    _terminal: [DomListenerGuard; 2],
}

#[derive(Clone, Default)]
pub(crate) struct TouchClaims {
    mounted: Rc<RefCell<ElementGuards<Guard>>>,
    contacts: Rc<RefCell<Vec<Contact>>>,
}

impl TouchClaims {
    pub(super) fn begin(
        &self,
        pointer: i32,
        origin: Element,
        chain: &[(NodeId, Element)],
        captures: &SharedCaptures,
    ) {
        self.end(pointer);
        let mounted = self.mounted.borrow();
        let Some((element, guard)) = chain.iter().find_map(|(id, _)| mounted.get(*id)) else { return };
        let mut contacts = self.contacts.borrow_mut();
        if contacts.len() == MAX_ACTIVE_POINTERS {
            return;
        }
        // A child can be detached separately from the control. Pointerdown runs
        // before touchstart, while the browser can still observe its listener.
        let guard = if element.is_same_node(Some(&origin)) {
            Rc::clone(guard)
        } else if let Some(other) = contacts.iter().find(|c| c.origin == origin) {
            Rc::clone(&other.guard)
        } else {
            self.listen(&origin, captures)
        };
        // A detached target may never bubble to the window. Touch identifiers and
        // pointer ids are unrelated, so retire the origin on its last touch.
        let terminal = ["touchend", "touchcancel"].map(|name| {
            let weak = Rc::downgrade(&self.contacts);
            let cb = Closure::<dyn Fn(Event)>::new(move |ev: Event| {
                if let Some(contacts) = weak.upgrade()
                    && let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok())
                    && ev.dyn_ref::<TouchEvent>().is_none_or(|t| t.target_touches().length() == 0)
                {
                    contacts.borrow_mut().retain(|c| c.origin != target);
                }
            });
            DomListenerGuard::attach_with(origin.clone().into(), name, false, true, cb)
        });
        contacts.push(Contact { pointer, origin, guard, _terminal: terminal });
    }

    fn listen(&self, el: &Element, captures: &SharedCaptures) -> Guard {
        let contacts = Rc::downgrade(&self.contacts);
        let captures = Rc::clone(captures);
        let cb = Closure::<dyn Fn(Event)>::new(move |ev: Event| {
            if !ev.cancelable() || ev.default_prevented() {
                return;
            }
            let Some(contacts) = contacts.upgrade() else { return };
            let Some(origin) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
            let captures = captures.borrow();
            if contacts.borrow().iter().any(|c| c.origin == origin && captures.get(c.pointer).is_some_and(|s| s.is_claimed)) {
                ev.prevent_default();
            }
        });
        Rc::new(DomListenerGuard::attach_active(el.clone().into(), "touchmove", cb))
    }

    pub(crate) fn sync(&self, nodes: &ListenedNodes, live: &HashMap<NodeId, Element>, captures: &SharedCaptures) {
        self.mounted.borrow_mut().sync(nodes, live, |el| self.listen(el, captures));
    }

    pub(super) fn end(&self, pointer: i32) {
        self.contacts.borrow_mut().retain(|c| c.pointer != pointer);
    }

    pub(super) fn end_all(&self) {
        self.contacts.borrow_mut().clear();
    }

    pub(crate) fn clear(&self) {
        self.end_all();
        *self.mounted.borrow_mut() = ElementGuards::default();
    }
}
