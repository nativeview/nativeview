//! `wasm32` root-delegated `Pointer*` event handlers, synchronous declarative pointer capture
//! (`data-nv-capture="primary"` -> `setPointerCapture`), and W3C `pointerover`/`pointerout` ->
//! non-bubbling `PointerLeave` (bottom-up) / `PointerEnter` (top-down) synthesis.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventFlags, InteractionEvent, NodeId, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::input::{local_norm, PointerGeometry};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::Interaction;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::events::{
    collect_ancestors, find_capture_target_in_chain, owned_target, resolve_pointerdown_dispatch,
    target_to_element, DomListenerGuard,
};
use crate::events_dom::EventSinks;

/// Active declarative pointer capture with cached capture-owner bounding rect.
///
/// The rect is measured once, on the capturing `pointerdown`'s norm, so 120 Hz `pointermove`
/// triggers 0 layout reflows, while capture-phase `window` `scroll` and `resize` guards lazily
/// clear the cache so mid-drag scrolling or resizing re-measures cleanly on the next pointer
/// sample and detaches on drop.
pub(crate) struct ActivePointerCapture {
    pub(crate) pointer_id: i32,
    pub(crate) node_id: NodeId,
    pub(crate) element: web_sys::Element,
    rect: Rc<Cell<Option<LayoutRect>>>,
    _invalidation_guards: Vec<DomListenerGuard>,
}

impl ActivePointerCapture {
    fn new(pointer_id: i32, node_id: NodeId, element: web_sys::Element) -> Self {
        let rect = Rc::new(Cell::new(None));
        let mut guards = Vec::new();
        if let Some(win) = web_sys::window() {
            let win_target: web_sys::EventTarget = win.into();
            for event_name in ["scroll", "resize"] {
                let cell = Rc::clone(&rect);
                let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| {
                    cell.set(None);
                });
                guards.push(DomListenerGuard::attach(
                    win_target.clone(),
                    event_name,
                    true,
                    cb,
                ));
            }
        }
        Self {
            pointer_id,
            node_id,
            element,
            rect,
            _invalidation_guards: guards,
        }
    }

    fn norm_for(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        local_norm(self, self.node_id, x, y)
    }
}

/// The capture owner's DOM box (X3): the cached client rect, re-measured after a scroll or
/// resize invalidated it. Only the capture owner has a box here.
impl PointerGeometry for ActivePointerCapture {
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        if node != self.node_id {
            return None;
        }
        if let Some(cached) = self.rect.get() {
            return Some(cached);
        }
        let r = self.element.get_bounding_client_rect();
        let fresh = LayoutRect {
            x: r.left() as f32,
            y: r.top() as f32,
            width: r.width() as f32,
            height: r.height() as f32,
        };
        self.rect.set(Some(fresh));
        Some(fresh)
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_pointer_event(
    sinks: &EventSinks,
    target_id: NodeId,
    kind: InteractionEvent,
    pe: &web_sys::PointerEvent,
    btn: u8,
    btns: u16,
    extra: EventFlags,
    norm: Option<(f32, f32)>,
) {
    let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
    let pid = pe.pointer_id().max(0) as u32;
    let ptype = pointer_type_code(pe);
    let flags = pointer_flags(pe, btn, extra);
    sinks.emit(|q, sid, ts| {
        q.push_pointer_ex_norm(sid, target_id, ts, kind, x, y, pid, btns, ptype, flags, norm);
    });
}

#[inline]
fn pointer_type_code(pe: &web_sys::PointerEvent) -> u8 {
    let kind = pe.pointer_type();
    if kind == "pen" {
        NV_POINTER_TYPE_PEN
    } else if kind == "touch" {
        NV_POINTER_TYPE_TOUCH
    } else {
        NV_POINTER_TYPE_MOUSE
    }
}

#[inline]
fn pointer_flags(pe: &web_sys::PointerEvent, button: u8, extra: EventFlags) -> EventFlags {
    (EventFlags::from_modifiers(
        pe.meta_key(),
        pe.ctrl_key(),
        pe.shift_key(),
        pe.alt_key(),
        false,
    ) | extra)
        .with_pointer_button(button)
}

fn on_root(
    root: &web_sys::Element,
    name: &'static str,
    cb: impl Fn(web_sys::Event) + 'static,
) -> DomListenerGuard {
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
    DomListenerGuard::attach(root.clone().into(), name, false, cb)
}

#[inline]
fn is_dom_disabled(el: &web_sys::Element) -> bool {
    el.has_attribute("disabled") || el.get_attribute("aria-disabled").as_deref() == Some("true")
}

/// Attaches core delegated pointer listeners (`pointerdown`, `pointerup`, `pointercancel`,
/// `lostpointercapture`) on `root`.
pub(crate) fn attach_pointer_core(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> [DomListenerGuard; 4] {
    [
        attach_pointerdown(root, sinks, active_capture),
        attach_pointerup(root, sinks, active_capture),
        attach_pointercancel(root, sinks, active_capture),
        attach_lostpointercapture(root, sinks, active_capture),
    ]
}

/// Attaches lazy `pointermove` listener on `root` (only installed when a `PointerMove`
/// subscriber is active on the surface).
pub(crate) fn attach_pointer_move(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    attach_pointermove(root, sinks, active_capture)
}

/// Attaches `pointerover` + `pointerout` on `root` to synthesize non-bubbling W3C `PointerLeave`
/// (bottom-up) and `PointerEnter` (top-down) transitions via a reusable `entered_chain`.
pub(crate) fn attach_pointer_hover(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> [DomListenerGuard; 2] {
    [
        attach_pointerover(root, sinks, entered_chain),
        attach_pointerout(root, sinks, entered_chain),
    ]
}

fn attach_pointerdown(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let capture = Rc::clone(active_capture);
    on_root(root, "pointerdown", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let existing_cap = capture
            .borrow()
            .as_ref()
            .filter(|c| c.pointer_id == pe.pointer_id())
            .map(|c| c.node_id);
        let chain = collect_ancestors(&el, &r);

        let mut captured = false;
        if pe.button() == 0 && !chain.is_empty() {
            let cap_idx = {
                let st = sinks.state.borrow();
                let meta: Vec<(NodeId, bool, bool)> = chain
                    .iter()
                    .map(|(id, node_el)| {
                        (
                            *id,
                            is_dom_disabled(node_el),
                            node_el.get_attribute("data-nv-capture").as_deref() == Some("primary"),
                        )
                    })
                    .collect();
                find_capture_target_in_chain(&st, &meta)
            };
            if let Some(idx) = cap_idx {
                let (cap_id, cap_el) = &chain[idx];
                if cap_el.set_pointer_capture(pe.pointer_id()).is_ok() {
                    *capture.borrow_mut() =
                        Some(ActivePointerCapture::new(pe.pointer_id(), *cap_id, cap_el.clone()));
                    captured = true;
                }
            }
        }

        let chain_ids: Vec<NodeId> = chain.iter().map(|&(id, _)| id).collect();
        let Some((target_id, extra)) = resolve_pointerdown_dispatch(
            &sinks.state.borrow(),
            &chain_ids,
            existing_cap,
            captured,
            pe.button(),
        ) else {
            return;
        };
        let norm = if extra.contains(EventFlags::CAPTURE) {
            capture
                .borrow()
                .as_ref()
                .filter(|c| c.pointer_id == pe.pointer_id())
                .and_then(|c| c.norm_for(pe.client_x() as f32, pe.client_y() as f32))
        } else {
            None
        };
        emit_pointer_event(
            &sinks,
            target_id,
            InteractionEvent::PointerDown,
            pe,
            pe.button().clamp(0, 7) as u8,
            pe.buttons(),
            extra,
            norm,
        );
    })
}

fn attach_pointermove(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let capture = Rc::clone(active_capture);
    on_root(root, "pointermove", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let cap_info = capture
            .borrow()
            .as_ref()
            .filter(|c| c.pointer_id == pe.pointer_id())
            .map(|c| (c.node_id, c.norm_for(x, y)));
        let (target_id, extra, norm) = if let Some((cap_id, norm)) = cap_info {
            if !sinks
                .state
                .borrow()
                .listens::<Interaction>(cap_id, InteractionEvent::PointerMove)
            {
                return;
            }
            (cap_id, EventFlags::CAPTURE | EventFlags::NO_BUBBLE, norm)
        } else {
            if !sinks
                .state
                .borrow()
                .tracker
                .has_active_of::<Interaction>(InteractionEvent::PointerMove)
            {
                return;
            }
            let chain = collect_ancestors(&el, &r);
            let Some(&(leaf_id, _)) = chain.first() else { return };
            let listens = sinks
                .find(&chain, |st, id| {
                    st.listens::<Interaction>(id, InteractionEvent::PointerMove)
                })
                .is_some();
            if !listens {
                return;
            }
            (leaf_id, EventFlags::EMPTY, None)
        };
        emit_pointer_event(
            &sinks,
            target_id,
            InteractionEvent::PointerMove,
            pe,
            pe.button().clamp(0, 7) as u8,
            pe.buttons(),
            extra,
            norm,
        );
    })
}

fn attach_pointerup(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let capture = Rc::clone(active_capture);
    on_root(root, "pointerup", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let release_primary = pe.button() == 0 || pe.buttons() == 0;
        let cap_info = {
            let mut slot = capture.borrow_mut();
            if slot.as_ref().is_some_and(|c| c.pointer_id == pe.pointer_id()) {
                if release_primary {
                    slot.take().map(|c| {
                        let norm = c.norm_for(x, y);
                        let _ = c.element.release_pointer_capture(pe.pointer_id());
                        (c.node_id, norm)
                    })
                } else {
                    slot.as_ref().map(|c| (c.node_id, c.norm_for(x, y)))
                }
            } else {
                None
            }
        };
        let (target_id, extra, norm) = if let Some((cap_id, norm)) = cap_info {
            if !sinks
                .state
                .borrow()
                .listens::<Interaction>(cap_id, InteractionEvent::PointerUp)
            {
                return;
            }
            (cap_id, EventFlags::CAPTURE | EventFlags::NO_BUBBLE, norm)
        } else {
            let chain = collect_ancestors(&el, &r);
            let Some(&(leaf_id, _)) = chain.first() else { return };
            let listens = sinks
                .find(&chain, |st, id| {
                    st.listens::<Interaction>(id, InteractionEvent::PointerUp)
                })
                .is_some();
            if !listens {
                return;
            }
            (leaf_id, EventFlags::EMPTY, None)
        };
        emit_pointer_event(
            &sinks,
            target_id,
            InteractionEvent::PointerUp,
            pe,
            pe.button().clamp(0, 7) as u8,
            pe.buttons(),
            extra,
            norm,
        );
    })
}

fn attach_pointercancel(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let capture = Rc::clone(active_capture);
    on_root(root, "pointercancel", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let cap_target = {
            let mut slot = capture.borrow_mut();
            if slot.as_ref().is_some_and(|c| c.pointer_id == pe.pointer_id()) {
                slot.take().map(|c| c.node_id)
            } else {
                None
            }
        };
        let (target_id, extra) = if let Some(cap_id) = cap_target {
            if !sinks
                .state
                .borrow()
                .listens::<Interaction>(cap_id, InteractionEvent::PointerCancel)
            {
                return;
            }
            (cap_id, EventFlags::CAPTURE | EventFlags::NO_BUBBLE)
        } else {
            let chain = collect_ancestors(&el, &r);
            let Some(&(leaf_id, _)) = chain.first() else { return };
            let listens = sinks
                .find(&chain, |st, id| {
                    st.listens::<Interaction>(id, InteractionEvent::PointerCancel)
                })
                .is_some();
            if !listens {
                return;
            }
            (leaf_id, EventFlags::EMPTY)
        };
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let pid = pe.pointer_id().max(0) as u32;
        let ptype = pointer_type_code(pe);
        let flags = pointer_flags(pe, 0, extra);
        sinks.emit(|q, sid, ts| {
            q.push_pointer_ex(
                sid,
                target_id,
                ts,
                InteractionEvent::PointerCancel,
                x,
                y,
                pid,
                0,
                ptype,
                flags,
            );
        });
    })
}

fn attach_lostpointercapture(
    root: &web_sys::Element,
    sinks: &EventSinks,
    active_capture: &Rc<RefCell<Option<ActivePointerCapture>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let capture = Rc::clone(active_capture);
    on_root(root, "lostpointercapture", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        if !target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &r)) {
            return;
        }
        let cap_id = {
            let mut slot = capture.borrow_mut();
            if slot.as_ref().is_some_and(|c| c.pointer_id == pe.pointer_id()) {
                slot.take().map(|c| c.node_id)
            } else {
                None
            }
        };
        let Some(cap_id) = cap_id else { return };
        if !sinks
            .state
            .borrow()
            .listens::<Interaction>(cap_id, InteractionEvent::PointerCancel)
        {
            return;
        }
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let pid = pe.pointer_id().max(0) as u32;
        let ptype = pointer_type_code(pe);
        let flags = pointer_flags(pe, 0, EventFlags::CAPTURE | EventFlags::NO_BUBBLE);
        sinks.emit(|q, sid, ts| {
            q.push_pointer_ex(
                sid,
                cap_id,
                ts,
                InteractionEvent::PointerCancel,
                x,
                y,
                pid,
                0,
                ptype,
                flags,
            );
        });
    })
}

fn attach_pointerover(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let entered = Rc::clone(entered_chain);
    on_root(root, "pointerover", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let next_ancestors = collect_ancestors(&el, &r);
        let (to_leave, to_enter) = {
            let mut prev = entered.borrow_mut();
            let st = sinks.state.borrow();
            let mut leaves = Vec::new();
            for &id in prev.iter() {
                if !next_ancestors.iter().any(|(nid, _)| *nid == id)
                    && st.listens::<Interaction>(id, InteractionEvent::PointerLeave)
                {
                    leaves.push(id);
                }
            }
            let mut enters = Vec::new();
            for &(id, _) in next_ancestors.iter().rev() {
                if !prev.contains(&id)
                    && st.listens::<Interaction>(id, InteractionEvent::PointerEnter)
                {
                    enters.push(id);
                }
            }
            prev.clear();
            prev.extend(next_ancestors.iter().map(|&(id, _)| id));
            (leaves, enters)
        };
        if to_leave.is_empty() && to_enter.is_empty() {
            return;
        }
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let pid = pe.pointer_id().max(0) as u32;
        let btns = pe.buttons();
        let ptype = pointer_type_code(pe);
        let flags = pointer_flags(pe, 0, EventFlags::NO_BUBBLE);
        sinks.emit(|q, sid, ts| {
            for id in to_leave {
                q.push_pointer_ex(
                    sid,
                    id,
                    ts,
                    InteractionEvent::PointerLeave,
                    x,
                    y,
                    pid,
                    btns,
                    ptype,
                    flags,
                );
            }
            for id in to_enter {
                q.push_pointer_ex(
                    sid,
                    id,
                    ts,
                    InteractionEvent::PointerEnter,
                    x,
                    y,
                    pid,
                    btns,
                    ptype,
                    flags,
                );
            }
        });
    })
}

fn attach_pointerout(
    root: &web_sys::Element,
    sinks: &EventSinks,
    entered_chain: &Rc<RefCell<Vec<NodeId>>>,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let entered = Rc::clone(entered_chain);
    on_root(root, "pointerout", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        if !target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &r)) {
            return;
        }
        if let Some(rel_el) = target_to_element(pe.related_target())
            && owned_target(&rel_el, &r)
        {
            return;
        }
        let to_leave = {
            let mut prev = entered.borrow_mut();
            let st = sinks.state.borrow();
            let leaves: Vec<NodeId> = prev
                .iter()
                .copied()
                .filter(|&id| st.listens::<Interaction>(id, InteractionEvent::PointerLeave))
                .collect();
            prev.clear();
            leaves
        };
        if to_leave.is_empty() {
            return;
        }
        let (x, y) = (pe.client_x() as f32, pe.client_y() as f32);
        let pid = pe.pointer_id().max(0) as u32;
        let btns = pe.buttons();
        let ptype = pointer_type_code(pe);
        let flags = pointer_flags(pe, 0, EventFlags::NO_BUBBLE);
        sinks.emit(|q, sid, ts| {
            for id in to_leave {
                q.push_pointer_ex(
                    sid,
                    id,
                    ts,
                    InteractionEvent::PointerLeave,
                    x,
                    y,
                    pid,
                    btns,
                    ptype,
                    flags,
                );
            }
        });
    })
}
