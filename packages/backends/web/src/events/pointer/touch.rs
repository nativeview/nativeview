//! A touch sequence keeps its original DOM target, even after pointer capture moves
//! to another node. Keep the non-passive listener with that target through unmount.
//! Browser scrolling can cancel every pointer at once, even if the moving finger
//! is outside the surface. While contacts are down, also guard the whole window.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{NodeId, hash::HashMap};
use nativeview_engine::tracker::MAX_ACTIVE_POINTERS;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, Event, EventTarget, TouchEvent};

use super::SharedCaptures;
use crate::events::{DomListenerGuard, ListenedNodes, hooks::ElementGuards};

type Guard = Rc<DomListenerGuard>;

struct Contact {
    pointer: i32,
    origin: Element,
    guard: Guard,
    _terminal: [DomListenerGuard; 2],
}

#[derive(Default)]
struct Session {
    contacts: Vec<Contact>,
    guards: Option<[DomListenerGuard; 2]>,
}

impl Session {
    fn retain(&mut self, keep: impl FnMut(&Contact) -> bool) {
        self.contacts.retain(keep);
        if self.contacts.is_empty() {
            self.guards = None;
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct TouchClaims {
    mounted: Rc<RefCell<ElementGuards<Guard>>>,
    session: Rc<RefCell<Session>>,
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
        let mut session = self.session.borrow_mut();
        if session.contacts.len() == MAX_ACTIVE_POINTERS {
            return;
        }
        // A child can be detached separately from the control. Pointerdown runs
        // before touchstart, while the browser can still observe its listener.
        let guard = if element.is_same_node(Some(&origin)) {
            Rc::clone(guard)
        } else if let Some(other) = session.contacts.iter().find(|c| c.origin == origin) {
            Rc::clone(&other.guard)
        } else {
            Rc::new(self.listen(origin.clone().into(), captures))
        };
        if session.guards.is_none() {
            let weak = Rc::downgrade(&self.session);
            if let Some(doc) = origin.owner_document()
                && let Some(window) = doc.default_view()
            {
                let target = doc.clone().into();
                let hidden = Closure::<dyn Fn(Event)>::new(move |_| {
                    if doc.hidden() && let Some(session) = weak.upgrade() {
                        session.borrow_mut().retain(|_| false);
                    }
                });
                session.guards = Some([
                    self.listen(window.into(), captures),
                    DomListenerGuard::attach(target, "visibilitychange", false, hidden),
                ]);
            }
        }
        // A detached target may never bubble to the window. Touch identifiers and
        // pointer ids are unrelated, so retire the origin on its last touch.
        let terminal = ["touchend", "touchcancel"].map(|name| {
            let weak = Rc::downgrade(&self.session);
            let cb = Closure::<dyn Fn(Event)>::new(move |ev: Event| {
                if let Some(session) = weak.upgrade()
                    && let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok())
                    && ev.dyn_ref::<TouchEvent>().is_none_or(|t| t.target_touches().length() == 0)
                {
                    session.borrow_mut().retain(|c| c.origin != target);
                }
            });
            DomListenerGuard::attach_with(origin.clone().into(), name, false, true, cb)
        });
        session.contacts.push(Contact { pointer, origin, guard, _terminal: terminal });
    }

    fn listen(&self, target: EventTarget, captures: &SharedCaptures) -> DomListenerGuard {
        let weak = Rc::downgrade(&self.session);
        let captures = Rc::clone(captures);
        let cb = Closure::<dyn Fn(Event)>::new(move |ev: Event| {
            if !ev.cancelable() || ev.default_prevented() {
                return;
            }
            let Some(session) = weak.upgrade() else { return };
            let captures = captures.borrow();
            if session.borrow().contacts.iter().any(|c| captures.get(c.pointer).is_some_and(|s| s.is_claimed)) {
                ev.prevent_default();
            }
        });
        DomListenerGuard::attach_with(target, "touchmove", true, false, cb)
    }

    pub(crate) fn sync(&self, nodes: &ListenedNodes, live: &HashMap<NodeId, Element>, captures: &SharedCaptures) {
        self.mounted.borrow_mut().sync(nodes, live, |el| Rc::new(self.listen(el.clone().into(), captures)));
    }

    pub(super) fn end(&self, pointer: i32) {
        self.session.borrow_mut().retain(|c| c.pointer != pointer);
    }

    pub(crate) fn end_all(&self) {
        self.session.borrow_mut().retain(|_| false);
    }

    pub(crate) fn clear(&self) {
        self.end_all();
        *self.mounted.borrow_mut() = ElementGuards::default();
    }
}
