//! `wasm32` root-delegated `Pointer*` listeners. The DOM is the Web host's hit tester and the
//! browser runs W3C pointer capture itself, so this host keeps no tracker: it maps each
//! `PointerEvent` (id, type, `isPrimary`, pen / touch [`NvPointerExt`]) onto targeted NV events
//! and keeps one capture slot per `pointerId` ([`PointerCaptures`]) for routing and norms.
//!
//! Captures start from declarative `OnPrimaryDown` owners (`data-nv-capture="primary"`) and from
//! app `EventCx::set_pointer_capture` requests ([`crate::WebBackend::request_pointer_capture`]);
//! the browser's `gotpointercapture` / `lostpointercapture` become `GotPointerCapture` /
//! `LostPointerCapture` and end a slot, exactly as the core resolver orders them on other hosts.

pub mod hold;
mod hover;
pub mod scrub;
mod touch;

pub(crate) use touch::TouchClaims;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventFlags, InteractionEvent, NodeId, NvEvent, NvPointerExt, PointerEventInput,
    NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::input::{local_norm, PointerGeometry};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerType};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::Interaction;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

pub(crate) use hover::{attach_pointer_hover, SharedHover};

use crate::events::capture_slots::{CaptureSlot, CaptureSlots};
use crate::events::drag::on_root;
use crate::events::{
    collect_ancestors_into, drag_owner, find_capture_target_in_chain, for_each_owned_ancestor, owned_target,
    resolve_pointerdown_dispatch, target_to_element, DomListenerGuard, WebEventState,
};
use crate::events_dom::EventSinks;

/// The live browser captures, one slot per `pointerId`.
pub(crate) type PointerCaptures = CaptureSlots<web_sys::Element>;
pub(crate) type SharedCaptures = Rc<RefCell<PointerCaptures>>;
/// A listener's reused `data-nv-id` ancestor chain (no per-event `Vec`).
type ChainScratch = RefCell<Vec<(NodeId, web_sys::Element)>>;

/// Keep the scratch capacity between events without pinning a detached subtree.
struct ClearChain<'a>(&'a ChainScratch);

impl Drop for ClearChain<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().clear();
    }
}

const CAPTURED: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

/// Measures a capture owner's DOM box through the slot cache (X3: only the owner has a box).
struct OwnerGeometry<'a> {
    captures: &'a PointerCaptures,
    slot: &'a CaptureSlot<web_sys::Element>,
}

impl PointerGeometry for OwnerGeometry<'_> {
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        (node == self.slot.node_id).then(|| {
            self.captures.owner_rect(self.slot, |el| {
                let r = el.get_bounding_client_rect();
                LayoutRect { x: r.left() as f32, y: r.top() as f32, width: r.width() as f32, height: r.height() as f32 }
            })
        })
    }
}

/// `pointer_id`'s capture owner and its target-local norm at `(x, y)`.
fn captured_target(captures: &PointerCaptures, pointer_id: i32, x: f32, y: f32) -> Option<(NodeId, Option<(f32, f32)>)> {
    let slot = captures.get(pointer_id)?;
    Some((slot.node_id, local_norm(&OwnerGeometry { captures, slot }, slot.node_id, x, y)))
}

/// One `PointerEvent` decoded into NV pointer fields.
struct Sample {
    x: f32,
    y: f32,
    pointer_id: u32,
    buttons: u16,
    pointer_type: u8,
    primary: bool,
    flags: EventFlags,
    ext: Option<NvPointerExt>,
}

/// Viewport origin of the mount root so pointer coordinates share the exact mount-root surface
/// space used by `LayoutEvent::Layout` (matching Native/Skia/Headless).
#[inline]
pub(super) fn root_origin(root: &web_sys::Element) -> (f32, f32) {
    let r = root.get_bounding_client_rect();
    (r.left() as f32, r.top() as f32)
}

impl Sample {
    /// `button`: the W3C changed button (`-1` for none), carried as the pointer-button flag.
    /// Coordinates are normalized into mount-root surface space (`client - root_origin`).
    pub(super) fn new(pe: &web_sys::PointerEvent, button: i16, root: &web_sys::Element) -> Self {
        let pointer_type = pointer_type_code(pe);
        let flags = EventFlags::from_modifiers(pe.meta_key(), pe.ctrl_key(), pe.shift_key(), pe.alt_key(), false)
            .with_pointer_button(button.clamp(0, 7) as u8);
        let (ox, oy) = root_origin(root);
        Self {
            x: pe.client_x() as f32 - ox,
            y: pe.client_y() as f32 - oy,
            pointer_id: pe.pointer_id().max(0) as u32,
            buttons: pe.buttons(),
            pointer_type,
            primary: pe.is_primary(),
            flags,
            ext: pointer_ext(pe, pointer_type),
        }
    }

    /// A held contact, sampled outside a DOM event (normalized to mount-root surface space).
    pub(super) fn of_contact(c: scrub::Contact, root: &web_sys::Element) -> Self {
        let (ox, oy) = root_origin(root);
        Self {
            x: c.at[0] - ox,
            y: c.at[1] - oy,
            pointer_id: c.key.id,
            buttons: 1,
            pointer_type: c.key.kind.as_u8(),
            primary: true,
            flags: EventFlags::EMPTY,
            ext: None,
        }
    }

    fn emit(&self, sinks: &EventSinks, node: NodeId, kind: InteractionEvent, extra: EventFlags, norm: Option<(f32, f32)>) {
        sinks.emit(|q, sid, ts| {
            let ev = NvEvent::pointer(PointerEventInput {
                surface: sid,
                node,
                timestamp: ts,
                event: kind,
                x: self.x,
                y: self.y,
                pointer_id: self.pointer_id,
                buttons: self.buttons,
                pointer_type: self.pointer_type,
                primary: self.primary,
                flags: self.flags.union(extra),
                norm,
            });
            let _ = q.try_push_pointer(ev, self.ext, &[]);
        });
    }
}

#[inline]
fn pointer_type_code(pe: &web_sys::PointerEvent) -> u8 {
    match pe.pointer_type().as_str() {
        "pen" => NV_POINTER_TYPE_PEN,
        "touch" => NV_POINTER_TYPE_TOUCH,
        _ => NV_POINTER_TYPE_MOUSE,
    }
}

/// Pen / touch properties (mouse pressure is synthetic in browsers, so mice carry none). Values
/// are clamped into the ranges ingress validation accepts.
pub fn pointer_ext(pe: &web_sys::PointerEvent, ptype: u8) -> Option<NvPointerExt> {
    if ptype == NV_POINTER_TYPE_MOUSE {
        return None;
    }
    let fit = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.max(lo).min(hi) } else { 0.0 };
    Some(NvPointerExt {
        pressure: fit(pe.pressure(), 0.0, 1.0),
        tangential_pressure: fit(pe.tangential_pressure(), -1.0, 1.0),
        tilt_x: fit(pe.tilt_x() as f32, -90.0, 90.0),
        tilt_y: fit(pe.tilt_y() as f32, -90.0, 90.0),
        twist: fit(pe.twist() as f32, 0.0, 359.0),
        width: fit(pe.width() as f32, 0.0, f32::MAX),
        height: fit(pe.height() as f32, 0.0, f32::MAX),
        coalesced_count: 0,
    })
}

#[inline]
fn is_dom_disabled(el: &web_sys::Element) -> bool {
    el.has_attribute("disabled") || el.get_attribute("aria-disabled").as_deref() == Some("true")
}

/// `CAPTURE` for a finger that the browser keeps at the element where it came down (W3C implicit capture), as on every
/// other host. A gesture that takes the pointer needs to know who has it.
fn implicit_capture(pe: &web_sys::PointerEvent) -> EventFlags {
    let is_kept = pointer_type_code(pe) != NV_POINTER_TYPE_MOUSE
        && target_to_element(pe.target()).is_some_and(|el| el.has_pointer_capture(pe.pointer_id()));
    if is_kept { EventFlags::CAPTURE } else { EventFlags::EMPTY }
}

/// The event's owned target and its `data-nv-id` chain in `scratch` (`None`: foreign target).
fn owned_chain(ev: &web_sys::Event, root: &web_sys::Element, scratch: &ChainScratch) -> Option<web_sys::Element> {
    let el = target_to_element(ev.target()).filter(|el| owned_target(el, root))?;
    collect_ancestors_into(&el, root, &mut scratch.borrow_mut());
    Some(el)
}

/// The innermost chain node, when any chain node listens to `kind`.
fn bubbling_target(sinks: &EventSinks, chain: &[(NodeId, web_sys::Element)], kind: InteractionEvent) -> Option<NodeId> {
    let &(leaf, _) = chain.first()?;
    sinks.find(chain, |st, id| st.listens::<Interaction>(id, kind)).map(|_| leaf)
}

/// Core listeners: `pointerdown` / `pointermove`-less routing (`pointerup`, `pointercancel`),
/// `gotpointercapture` / `lostpointercapture`, capture-phase window `scroll` / `resize` guards,
/// and window-level `pointerup` / `pointercancel` / `blur` guards that clear `:active` on release
/// outside the mount root or chorded button release.
pub(crate) fn attach_pointer_core(
    root: &web_sys::Element,
    sinks: &EventSinks,
    captures: &SharedCaptures,
    touches: &TouchClaims,
) -> [DomListenerGuard; 10] {
    let epoch = captures.borrow().rect_epoch();
    let active_owner: Rc<std::cell::Cell<Option<i32>>> = Rc::new(std::cell::Cell::new(None));
    let win_target = || -> web_sys::EventTarget {
        web_sys::window().map_or_else(|| root.clone().into(), Into::into)
    };
    let window_guard = |name: &'static str| {
        let epoch = Rc::clone(&epoch);
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| epoch.set(epoch.get().wrapping_add(1)));
        DomListenerGuard::attach(win_target(), name, true, cb)
    };
    let window_active_release = |name: &'static str| {
        let touches = touches.clone();
        let owner = Rc::clone(&active_owner);
        let sinks = sinks.clone();
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
            touches.end(pe.pointer_id());
            if owner.get() == Some(pe.pointer_id()) {
                owner.set(None);
                if sinks.interaction.borrow_mut().sync_active_chain(&[]) {
                    sinks.notify_interaction_refresh();
                }
            }
        });
        DomListenerGuard::attach(win_target(), name, true, cb)
    };
    // Focus can enter an iframe while the browser still routes the captured pointer.
    let window_blur_release = {
        let owner = Rc::clone(&active_owner);
        let sinks = sinks.clone();
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| {
            if owner.take().is_some() && sinks.interaction.borrow_mut().sync_active_chain(&[]) {
                sinks.notify_interaction_refresh();
            }
        });
        DomListenerGuard::attach(win_target(), "blur", false, cb)
    };
    [
        attach_pointerdown(root, sinks, captures, &active_owner, touches.clone()),
        attach_routed(root, sinks, captures, "pointerup", InteractionEvent::PointerUp),
        attach_routed(root, sinks, captures, "pointercancel", InteractionEvent::PointerCancel),
        attach_capture_change(root, sinks, captures, "gotpointercapture"),
        attach_capture_change(root, sinks, captures, "lostpointercapture"),
        window_guard("scroll"),
        window_guard("resize"),
        window_active_release("pointerup"),
        window_active_release("pointercancel"),
        window_blur_release,
    ]
}

/// Lazy `pointermove` (installed only while a `PointerMove` subscriber exists).
pub(crate) fn attach_pointer_move(root: &web_sys::Element, sinks: &EventSinks, captures: &SharedCaptures) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let captures = Rc::clone(captures);
    let scratch = ChainScratch::default();
    on_root(root, "pointermove", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        if !sinks.state.borrow().tracker.has_active_of::<Interaction>(InteractionEvent::PointerMove) {
            return;
        }
        let s = Sample::new(pe, pe.button(), &r);
        if hold::cancelled(&s, false) {
            return;
        }
        let captured = captured_target(&captures.borrow(), pe.pointer_id(), pe.client_x() as f32, pe.client_y() as f32);
        if let Some((cap, norm)) = captured {
            s.emit(&sinks, cap, InteractionEvent::PointerMove, CAPTURED, norm);
            return;
        }
        let _clear = ClearChain(&scratch);
        if owned_chain(&ev, &r, &scratch).is_none() {
            return;
        }
        if let Some(leaf) = bubbling_target(&sinks, &scratch.borrow(), InteractionEvent::PointerMove) {
            s.emit(&sinks, leaf, InteractionEvent::PointerMove, implicit_capture(pe), None);
        }
    })
}

fn attach_pointerdown(
    root: &web_sys::Element,
    sinks: &EventSinks,
    captures: &SharedCaptures,
    active_owner: &Rc<std::cell::Cell<Option<i32>>>,
    touches: TouchClaims,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let captures = Rc::clone(captures);
    let active_owner = Rc::clone(active_owner);
    let scratch = ChainScratch::default();
    let active_ids = RefCell::new(Vec::new());
    let press = hold::PressSink::new(root, &sinks);
    on_root(root, "pointerdown", move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let _clear = ClearChain(&scratch);
        let Some(origin) = owned_chain(&ev, &r, &scratch) else { return };
        let chain = scratch.borrow();
        let pid = pe.pointer_id();
        if matches!(pointer_type_code(pe), NV_POINTER_TYPE_TOUCH | NV_POINTER_TYPE_PEN) {
            touches.begin(pid, origin, &chain, &captures);
        }
        let existing = captures.borrow().node_of(pid);
        let mut captured = false;
        let mut tracker_changed = false;
        if pe.is_primary() && pe.button() == 0 {
            let blocked = chain.iter().any(|(_, el)| is_dom_disabled(el));
            active_owner.set((!blocked).then_some(pid));
            tracker_changed = {
                let mut ids = active_ids.borrow_mut();
                ids.clear();
                if !blocked {
                    ids.extend(chain.iter().map(|&(id, _)| id));
                }
                sinks.interaction.borrow_mut().sync_active_chain(&ids)
            };
        }
        if pe.button() == 0 {
            let owner = {
                let st = sinks.state.borrow();
                let meta = chain.iter().map(|(id, el)| {
                    (*id, is_dom_disabled(el), el.get_attribute("data-nv-capture").as_deref() == Some("primary"))
                });
                find_capture_target_in_chain(&st, meta)
            };
            if let Some((id, el)) = owner.map(|i| &chain[i]) {
                captured = start_capture(&captures, pid, *id, el, false);
            } else if existing.is_none() {
                let is_mouse = pointer_type_code(pe) == NV_POINTER_TYPE_MOUSE;
                let control = target_to_element(ev.target()).and_then(|target| drag_owner(&target, is_mouse));
                let node = control.as_ref().and_then(|el| chain.iter().find(|(_, node)| node.contains(Some(el.as_ref()))));
                if let (Some(control), Some((id, _))) = (&control, node) {
                    // The browser keeps a finger at the thumb in the control. To capture it would take it from there. The
                    // drag is its own, so it is no claim of the app, which would stop it.
                    captured = if is_mouse {
                        start_capture(&captures, pid, *id, control, false)
                    } else {
                        captures.borrow_mut().begin(pid, *id, control.clone(), false).is_ok()
                    };
                }
            }
        }
        let st = sinks.state.borrow();
        let ids = chain.iter().map(|&(id, _)| id);
        let Some((target, extra)) = resolve_pointerdown_dispatch(&st, ids, existing, captured, pe.button()) else {
            drop(st);
            if tracker_changed {
                sinks.notify_interaction_refresh();
            }
            return;
        };
        drop(st);
        let s = Sample::new(pe, pe.button(), &r);
        let (cx, cy) = (pe.client_x() as f32, pe.client_y() as f32);
        let owner = captured_target(&captures.borrow(), pid, cx, cy).filter(|_| extra.contains(EventFlags::CAPTURE));
        let norm = if let Some((_, norm)) = owner {
            norm
        } else {
            chain.iter().find(|(id, _)| *id == target).and_then(|(_, el)| {
                let r = el.get_bounding_client_rect();
                nativeview_abi::target_local_norm(
                    r.left() as f32,
                    r.top() as f32,
                    r.width() as f32,
                    r.height() as f32,
                    cx,
                    cy,
                )
            })
        };
        if s.primary && pe.button() == 0 && s.pointer_type != NV_POINTER_TYPE_MOUSE {
            press.track(&s, target);
        }
        s.emit(&sinks, target, InteractionEvent::PointerDown, extra.union(implicit_capture(pe)), norm);
    })
}

/// `setPointerCapture(pointer_id)` on `el` plus its slot; `false` when the browser refuses (the
/// pointer is not active) or every slot is taken.
fn start_capture(
    captures: &SharedCaptures,
    pointer_id: i32,
    node: NodeId,
    el: &web_sys::Element,
    is_claimed: bool,
) -> bool {
    if el.set_pointer_capture(pointer_id).is_err() {
        return false;
    }
    match captures.borrow_mut().begin(pointer_id, node, el.clone(), is_claimed) {
        Ok(_) => true,
        Err(el) => {
            let _ = el.release_pointer_capture(pointer_id);
            false
        }
    }
}

/// `pointerup` / `pointercancel`: to the capture owner (`CAPTURE | NO_BUBBLE`) while captured, also if only somebody
/// else listens (a gesture can watch the whole surface), else bubbling from the hit. The browser releases the capture right after and fires
/// `lostpointercapture`, which ends the slot.
fn attach_routed(
    root: &web_sys::Element,
    sinks: &EventSinks,
    captures: &SharedCaptures,
    name: &'static str,
    kind: InteractionEvent,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let captures = Rc::clone(captures);
    let scratch = ChainScratch::default();
    on_root(root, name, move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let button = if kind == InteractionEvent::PointerCancel { -1 } else { pe.button() };
        let s = Sample::new(pe, button, &r);
        if hold::cancelled(&s, true) {
            return;
        }
        let captured = captured_target(&captures.borrow(), pe.pointer_id(), pe.client_x() as f32, pe.client_y() as f32);
        if let Some((cap, norm)) = captured {
            if sinks.state.borrow().tracker.has_active_of::<Interaction>(kind) {
                s.emit(&sinks, cap, kind, CAPTURED, norm);
            }
            return;
        }
        let _clear = ClearChain(&scratch);
        if owned_chain(&ev, &r, &scratch).is_none() {
            return;
        }
        if let Some(leaf) = bubbling_target(&sinks, &scratch.borrow(), kind) {
            s.emit(&sinks, leaf, kind, implicit_capture(pe), None);
        }
    })
}

/// `gotpointercapture` / `lostpointercapture` at a slot's element: `GotPointerCapture` /
/// `LostPointerCapture` (bubbling, like W3C) to its owner; a loss ends the slot. When a capture
/// moved to another node (a later `setPointerCapture`), the previous owner's loss arrives while the
/// slot already names the new one: it still gets its `LostPointerCapture`. A node that takes the pointer from an element
/// inside itself, where the browser kept it, has lost nothing.
fn attach_capture_change(
    root: &web_sys::Element,
    sinks: &EventSinks,
    captures: &SharedCaptures,
    name: &'static str,
) -> DomListenerGuard {
    let lost = name == "lostpointercapture";
    let kind = if lost { InteractionEvent::LostPointerCapture } else { InteractionEvent::GotPointerCapture };
    let r = root.clone();
    let sinks = sinks.clone();
    let captures = Rc::clone(captures);
    let scratch = ChainScratch::default();
    on_root(root, name, move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let Some(target) = target_to_element(ev.target()) else { return };
        let pid = pe.pointer_id();
        let (slot_owner, owns) = {
            let caps = captures.borrow();
            let Some(slot) = caps.get(pid) else { return };
            (slot.node_id, target.is_same_node(Some(&slot.element)).then_some(slot.node_id))
        };
        if lost && owns.is_some() {
            let _ = captures.borrow_mut().end(pid);
        }
        let _clear = ClearChain(&scratch);
        collect_ancestors_into(&target, &r, &mut scratch.borrow_mut());
        let chain = scratch.borrow();
        let owner = match owns {
            Some(owner) => owner,
            None if lost => match chain.first() {
                Some(&(id, _)) if id != slot_owner => id,
                _ => return,
            },
            None => return,
        };
        if sinks.find(&chain, |st, id| st.listens::<Interaction>(id, kind)).is_some() {
            Sample::new(pe, -1, &r).emit(&sinks, owner, kind, EventFlags::EMPTY, None);
        }
    })
}

/// Applies one app `set/releasePointerCapture` request against the DOM: a capture needs a live,
/// enabled owner element and an active pointer (the browser refuses an inactive one); a release
/// only drops the pointer from the node that holds it. Refused requests are dropped, as W3C
/// throws on them.
pub(crate) fn apply_capture_request(
    captures: &SharedCaptures,
    root: &web_sys::Element,
    st: &WebEventState,
    el: Option<&web_sys::Element>,
    req: PointerCaptureRequest,
) {
    let Ok(pid) = i32::try_from(req.key.id) else { return };
    if !req.capture {
        // A `NULL` release releases whichever node holds the capture.
        let holds = captures
            .borrow()
            .get(pid)
            .filter(|s| req.node.is_null() || s.node_id == req.node)
            .map(|s| s.element.clone());
        if let Some(el) = holds {
            // `lostpointercapture` follows and ends the slot.
            let _ = el.release_pointer_capture(pid);
        }
        return;
    }
    let Some(el) = el else { return };
    let (mut any, mut enabled) = (false, true);
    let owned = for_each_owned_ancestor(el, root, |id, e| {
        any = true;
        enabled &= !is_dom_disabled(e) && !st.is_disabled(id);
    });
    // Promoting implicit capture in place fires no DOM capture-change event.
    if owned && any && enabled
        && start_capture(captures, pid, req.node, el, req.key.kind != PointerType::Mouse)
        && req.after_down
    {
        hold::claimed(req.key);
    }
}

/// Lazy `ContextMenu` delegate (attached iff a listener exists): secondary button, context-menu
/// key and touch / pen long press ([`hold`]). Only an enabled listener takes a request from the
/// browser. The contact that made it goes on scrubbing the menu the app opens for it.
pub(crate) fn attach_contextmenu(root: &web_sys::Element, sinks: &EventSinks, hover: &SharedHover) -> Vec<DomListenerGuard> {
    let (r, st, scratch) = (root.clone(), sinks.clone(), ChainScratch::default());
    let listener = move |el: &web_sys::Element, input| {
        let _clear = ClearChain(&scratch);
        collect_ancestors_into(el, &r, &mut scratch.borrow_mut());
        let chain = scratch.borrow();
        let st = st.state.borrow();
        hold::find_trigger(&st, &chain, |id| {
            st.listens::<Interaction>(id, InteractionEvent::ContextMenu) && st.menu_inputs(id).take(input)
        })
    };
    let (root_el, sinks, hover) = (root.clone(), sinks.clone(), Rc::clone(hover));
    hold::attach_menu_requests(root, listener, move |(id, owner), request| {
        let [x, y] = request.at;
        // Where inside the listener it was requested: `Layout` rects do not follow scrolling.
        let r = owner.get_bounding_client_rect();
        let norm = nativeview_abi::target_local_norm(r.left() as f32, r.top() as f32, r.width() as f32, r.height() as f32, x, y);
        let (ox, oy) = root_origin(&root_el);
        if let Some(contact) = request.held {
            let (root, trigger, sinks, hover) = (root_el.clone(), owner.clone(), sinks.clone(), Rc::clone(&hover));
            scrub::begin_scrub(contact, Rc::new(scrub::NodeMenu { root, trigger, sinks, hover, seen_open: Default::default() }));
        }
        sinks.emit(|q, sid, ts| {
            q.push_context_menu_from(sid, *id, ts, x - ox, y - oy, request.source);
            if let Some((nx, ny)) = norm {
                q.set_target_local_norm(q.len() - 1, nx, ny);
            }
        });
    })
}

/// Per-element non-passive `wheel` listener attached strictly to an individual node that
/// subscribes to `InteractionEvent::Wheel`, keeping browser compositor wheel scrolling passive
/// across the rest of the page. Dispatches synchronously and calls `ev.prevent_default()` iff
/// the app invoked `EventCx::prevent_default()` during that dispatch.
pub(crate) fn attach_wheel_on_element(
    el: &web_sys::Element,
    root: &web_sys::Element,
    sinks: &EventSinks,
) -> DomListenerGuard {
    let own_el = el.clone();
    let r = root.clone();
    let sinks = sinks.clone();
    let scratch = ChainScratch::default();
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let Some(we) = ev.dyn_ref::<web_sys::WheelEvent>() else { return };
        let _clear = ClearChain(&scratch);
        if owned_chain(&ev, &r, &scratch).is_none() {
            return;
        }
        let target = {
            let chain = scratch.borrow();
            if chain.iter().any(|(_, cel)| is_dom_disabled(cel)) {
                return;
            }
            let st = sinks.state.borrow();
            // Dispatch strictly on the innermost subscribed element in `chain` so nested
            // per-element wheel listeners never double-dispatch, without swallowing un-prevented
            // events from outer non-NativeView host JS listeners.
            let innermost = chain
                .iter()
                .find(|&&(id, _)| st.listens::<Interaction>(id, InteractionEvent::Wheel));
            if !innermost.is_some_and(|(_, cel)| cel.is_same_node(Some(&own_el))) {
                return;
            }
            crate::events::resolve_wheel_dispatch(&st, chain.iter().map(|&(id, _)| id))
        };
        let Some(leaf) = target else { return };
        let (vw, vh) = {
            let chain = scratch.borrow();
            chain.first().map_or((800.0, 600.0), |(_, el)| {
                (el.client_width().max(1) as f64, el.client_height().max(1) as f64)
            })
        };
        let (dx, dy) = crate::events::normalize_dom_wheel_delta(
            we.delta_x(),
            we.delta_y(),
            we.delta_mode(),
            vw,
            vh,
        );
        let flags = EventFlags::from_modifiers(
            we.meta_key(),
            we.ctrl_key(),
            we.shift_key(),
            we.alt_key(),
            false,
        );
        if sinks.emit_preventable(|q, sid, ts| q.push_wheel(sid, leaf, ts, dx, dy, flags)) {
            ev.prevent_default();
        }
    });
    DomListenerGuard::attach_active(el.clone().into(), "wheel", cb)
}
