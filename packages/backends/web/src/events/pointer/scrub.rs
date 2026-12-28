//! Hold → drag → release over an open menu: the contact that opened it ([`super::hold`]) is fed to
//! the core [`TouchScrubber`], hit-testing what the menu shows through the browser on every sample.
//!
//! A control is highlighted by its own `:active` style ([`project_active`]) and activated by a
//! click, the path of a tap. What a menu is made of is its [`ScrubSurface`]: [`NodeMenu`] is any
//! menu the app mounted for its `ContextMenu` event.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventFlags, InteractionEvent, NodeId};
use nativeview_engine::tracker::{PointerKey, PointerType, ScrubHaptic, ScrubStep, TouchScrubber};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::hover::{enter_chain, SharedHover};
use super::{bubbling_target, Sample};
use crate::events::{collect_ancestors, owned_target, project_active, DomListenerGuard};
use crate::events_dom::EventSinks;

/// What a tap would activate.
const CONTROL_SELECTOR: &str = "button:not([disabled]):not([aria-disabled='true']),\
     [role='button']:not([aria-disabled='true']),[role^='menuitem']:not([aria-disabled='true']),\
     a[href],input:not([disabled]),[tabindex]:not([tabindex='-1']):not([aria-disabled='true'])";

/// A pointer and where it is.
#[derive(Debug, Clone, Copy)]
pub struct Contact {
    /// Stable pointer key identifying this contact across pointer events.
    pub key: PointerKey,
    /// Client position.
    pub at: [f32; 2],
}

impl Contact {
    /// Extracts a [`Contact`] snapshot from a browser `PointerEvent`.
    pub fn of(ev: &web_sys::PointerEvent) -> Self {
        let kind = PointerType::try_from_u8(super::pointer_type_code(ev)).unwrap_or(PointerType::Mouse);
        Self {
            key: PointerKey::new(kind, ev.pointer_id().max(0) as u32),
            at: [ev.client_x() as f32, ev.client_y() as f32],
        }
    }
}

/// What a contact is over: an element that a click activates.
#[derive(Debug, Clone)]
pub struct ScrubHit {
    /// DOM element targeted by the current scrub contact.
    pub el: web_sys::HtmlElement,
    /// A row the surface highlights itself, by its stable position (a live update may replace its
    /// element). `None`: a control, highlighted by its `:active` style.
    pub row: Option<u64>,
}

impl PartialEq for ScrubHit {
    fn eq(&self, other: &Self) -> bool {
        match (self.row, other.row) {
            (None, None) => self.el == other.el,
            (a, b) => a == b,
        }
    }
}

/// An open menu a held contact can scrub.
pub trait ScrubSurface {
    /// The mount root the menu lies in.
    fn root(&self) -> &web_sys::Element;
    /// What releasing at `at` would activate.
    fn hit_test(&self, at: [f32; 2]) -> Option<ScrubHit>;
    /// `false` once the menu closed without telling ([`end_scrub`]).
    fn is_open(&self) -> bool {
        true
    }
    /// `contact` was sampled over `target`; `changed`: the highlight has to move there.
    fn sampled(&self, contact: Contact, target: Option<&ScrubHit>, changed: bool);
}

/// The control around `el` that a tap would activate.
pub fn closest_control(el: &web_sys::Element) -> Option<web_sys::HtmlElement> {
    el.closest(CONTROL_SELECTOR).ok().flatten()?.dyn_into().ok()
}

/// The topmost element at client position `at` in the tree `root` is mounted in.
pub fn element_at(root: &web_sys::Element, at: [f32; 2]) -> Option<web_sys::Element> {
    let tree = root.get_root_node();
    match tree.dyn_ref::<web_sys::ShadowRoot>() {
        Some(shadow) => shadow.element_from_point(at[0], at[1]),
        None => root.owner_document()?.element_from_point(at[0], at[1]),
    }
}

/// One scrub, alive from the menu's opening until its contact ends.
struct Session {
    machine: TouchScrubber<ScrubHit>,
    contact: Contact,
    surface: Rc<dyn ScrubSurface>,
    _listeners: [DomListenerGuard; 6],
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// Whether a contact is scrubbing an open menu.
pub fn is_scrubbing() -> bool {
    with_session(|_| ()).is_some()
}

/// Starts scrubbing the just opened `surface` with the `contact` that opened it.
pub fn begin_scrub(contact: Contact, surface: Rc<dyn ScrubSurface>) {
    end_scrub();
    let Some(win) = web_sys::window() else { return };
    let listen = |name: &'static str, capture: bool, on_event: fn(&web_sys::Event)| {
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| on_event(&ev));
        DomListenerGuard::attach(win.clone().into(), name, capture, cb)
    };
    let listeners = [
        listen("pointerdown", true, |ev| on_pointer(ev, |s, c, _| s.begin(c.key, c.at))),
        listen("pointermove", true, |ev| on_pointer(ev, |s, c, hit| s.motion(c.key, c.at, hit))),
        listen("pointerup", true, |ev| on_pointer(ev, |s, c, hit| s.release(c.key, c.at, hit))),
        listen("pointercancel", true, |ev| on_pointer(ev, |s, c, _| s.cancel(c.key))),
        // The window's own: capturing would also see every element that loses focus.
        listen("blur", false, |_| cancel()),
        // Parts of the menu animate in under a finger that may already rest on their final place.
        listen("animationend", true, |_| resample_scrub()),
    ];
    let mut machine = TouchScrubber::new();
    let _ = machine.begin(contact.key, contact.at);
    SESSION.with(|cell| *cell.borrow_mut() = Some(Session { machine, contact, surface, _listeners: listeners }));
}

/// The menu closed: ends the scrub without activation.
pub fn end_scrub() {
    // Dropped outside the borrow.
    let session = SESSION.with(|cell| cell.borrow_mut().take());
    if let Some(mut s) = session
        && s.machine.reset().left.is_some()
    {
        project_active(s.surface.root(), None);
    }
}

/// Ends the scrub while its menu stays open.
fn cancel() {
    if let Some((contact, surface)) = with_session(|s| (s.contact, Rc::clone(&s.surface))) {
        end_scrub();
        surface.sampled(contact, None, true);
    }
}

/// Samples the resting contact again after the menu changed under it.
pub fn resample_scrub() {
    let Some((contact, surface)) = with_session(|s| (s.contact, Rc::clone(&s.surface))) else { return };
    let hit = surface.hit_test(contact.at);
    // The change may have rendered the highlighted row again, without its highlight.
    let again = hit.clone().filter(|h| h.row.is_some());
    let Some((step, again)) = with_session(|s| {
        let again = again.filter(|h| s.machine.target() == Some(h));
        (s.machine.motion(contact.key, contact.at, hit), again)
    }) else {
        return;
    };
    apply(&*surface, contact, &step);
    if again.is_some() {
        surface.sampled(contact, again.as_ref(), true);
    }
}

fn on_pointer(
    ev: &web_sys::Event,
    sample: fn(&mut TouchScrubber<ScrubHit>, Contact, Option<ScrubHit>) -> ScrubStep<ScrubHit>,
) {
    let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
    let contact = Contact::of(pe);
    let kind = pe.type_();
    let Some((surface, owned)) = with_session(|s| (Rc::clone(&s.surface), s.machine.owns(contact.key))) else { return };
    // The button was released where no `pointerup` reached the page.
    let released = contact.key.kind == PointerType::Mouse && kind == "pointermove" && pe.buttons() == 0;
    if owned && (released || !surface.is_open()) {
        return cancel();
    }
    let hit = (owned && kind != "pointercancel").then(|| surface.hit_test(contact.at)).flatten();
    // What changes is the scrubbing contact's highlight, also when a second one ends it.
    let Some((step, contact, over)) = with_session(|s| {
        let step = sample(&mut s.machine, contact, hit);
        if owned {
            s.contact = contact;
        }
        (step, s.contact, s.machine.contact().is_none())
    }) else {
        return;
    };
    let ended = if over { SESSION.with(|cell| cell.borrow_mut().take()) } else { None };
    // Outside the borrow: focus events and the activation may reach the app, which may close or
    // update the menu synchronously.
    if step != ScrubStep::NONE {
        apply(&*surface, contact, &step);
    } else if owned && !over {
        let target = with_session(|s| s.machine.target().cloned()).flatten();
        surface.sampled(contact, target.as_ref(), false);
    }
    drop(ended);
    if let Some(target) = step.activated {
        target.el.click();
    }
}

fn apply(surface: &dyn ScrubSurface, contact: Contact, step: &ScrubStep<ScrubHit>) {
    if step.left.is_some() || step.entered.is_some() {
        let entered = step.entered.as_ref();
        project_active(surface.root(), entered.filter(|h| h.row.is_none()).map(|h| h.el.as_ref()));
        surface.sampled(contact, entered, true);
    }
    if let Some(haptic) = step.haptic {
        vibrate(haptic);
    }
}

/// `navigator.vibrate`, where the browser has it (Safari and Firefox do not).
fn vibrate(haptic: ScrubHaptic) {
    let Some(nav) = web_sys::window().map(|w| w.navigator()) else { return };
    if let Ok(f) = js_sys::Reflect::get(nav.as_ref(), &JsValue::from_str("vibrate"))
        && let Some(f) = f.dyn_ref::<js_sys::Function>()
    {
        let _ = f.call1(nav.as_ref(), &JsValue::from(haptic.vibration_ms()));
    }
}

/// Whatever menu the app mounted for the `ContextMenu` event of `trigger`: the controls of an open
/// light-dismiss popover the trigger is not itself part of. The page under it is nothing.
pub(super) struct NodeMenu {
    pub root: web_sys::Element,
    pub trigger: web_sys::Element,
    pub sinks: EventSinks,
    pub hover: SharedHover,
    /// The app mounts the menu some time after the event.
    pub seen_open: Cell<bool>,
}

/// A light-dismiss popover.
const MENU_SELECTOR: &str = "[popover]:not([popover='manual'])";

impl ScrubSurface for NodeMenu {
    fn root(&self) -> &web_sys::Element {
        &self.root
    }

    fn hit_test(&self, at: [f32; 2]) -> Option<ScrubHit> {
        let el = closest_control(&element_at(&self.root, at).filter(|el| owned_target(el, &self.root))?)?;
        let popover = el.closest(MENU_SELECTOR).ok().flatten()?;
        (!popover.contains(Some(&self.trigger))).then_some(ScrubHit { el, row: None })
    }

    fn is_open(&self) -> bool {
        let open = self.root.query_selector_all(&format!("{MENU_SELECTOR}:popover-open")).is_ok_and(|menus| {
            (0..menus.length()).filter_map(|i| menus.item(i)).any(|menu| !menu.contains(Some(&self.trigger)))
        });
        if open {
            self.seen_open.set(true);
        }
        open || !self.seen_open.get()
    }

    /// The browser keeps targeting a touch contact at the element it went down on, so the nodes it
    /// is dragged over hear `PointerLeave` / `PointerEnter` / `PointerMove` from here.
    fn sampled(&self, contact: Contact, target: Option<&ScrubHit>, changed: bool) {
        let chain = target.map(|t| collect_ancestors(&t.el, &self.root)).unwrap_or_default();
        let sample = Sample::of_contact(contact, &self.root);
        if changed {
            let ids: Vec<NodeId> = chain.iter().map(|&(id, _)| id).collect();
            enter_chain(&self.sinks, &self.hover, &sample, &ids);
        }
        if self.sinks.state.borrow().tracker.has_active_of::<Interaction>(InteractionEvent::PointerMove)
            && let Some(leaf) = bubbling_target(&self.sinks, &chain, InteractionEvent::PointerMove)
        {
            sample.emit(&self.sinks, leaf, InteractionEvent::PointerMove, EventFlags::EMPTY, None);
        }
    }
}
