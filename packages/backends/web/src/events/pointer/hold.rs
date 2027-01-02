//! Context-menu requests of one surface: the browser's `contextmenu` (secondary button, keyboard,
//! Chromium's own touch long press) and a touch / pen long press of our own, because Safari on iOS
//! sends no `contextmenu`. Every menu a surface can open asks through here (core `ContextMenu`
//! listeners, the `nv.context_menu` plugin), so one gesture makes one request.
//!
//! The contact that made a request may go on scrubbing the menu it opened ([`super::scrub`]): from
//! the request on, the browser must neither pan with it nor derive a second request or a click.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nativeview_abi::runtime::{LONG_PRESS_MS, TOUCH_SLOP_DP};
use nativeview_abi::{EventFlags, InteractionEvent, MenuInput, MenuSource, NodeId};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::scrub::{is_scrubbing, Contact};
use crate::events::{derived_click, target_to_element, DomListenerGuard, EventSinks};

/// A surface and its menu plugins search the same innermost open layer.
/// Its root may have its own menu, but nothing behind it can be a trigger.
pub fn find_trigger(
    state: &crate::events::WebEventState,
    chain: &[(nativeview_abi::NodeId, web_sys::Element)],
    accepts: impl Fn(nativeview_abi::NodeId) -> bool,
) -> Option<(nativeview_abi::NodeId, web_sys::Element)> {
    if chain.iter().any(|(id, el)| state.is_disabled(*id) || super::is_dom_disabled(el)) {
        return None;
    }
    for (id, el) in chain {
        if accepts(*id) {
            return Some((*id, el.clone()));
        }
        if state.is_open_overlay(*id) {
            break;
        }
    }
    None
}

/// One request for a context menu.
#[derive(Debug, Clone, Copy)]
pub struct MenuRequest {
    /// Client position of the request.
    pub at: [f32; 2],
    /// How it was asked for.
    pub source: MenuSource,
    /// The contact that asked and is still down: it may scrub the menu it opens.
    pub held: Option<Contact>,
}

/// The pointer gesture in progress on a menu trigger.
#[derive(Default)]
struct Hold {
    /// The contact held down on a trigger (touch, pen, or the button that requests a menu).
    contact: Option<Contact>,
    /// The original press may still be waiting for a longer gesture deadline.
    press: Option<(PointerKey, NodeId, Weak<PressSink>)>,
    /// Only a primary contact can open a menu. A pen and a finger can each
    /// be primary, and a second finger must not revive the first one's press.
    cancelled: [Option<u32>; PointerType::COUNT],
    /// Where it went down.
    down: [f32; 2],
    timer: Option<(i32, Closure<dyn FnMut()>)>,
    /// A menu or app drag took the contact. Ignore the browser's derived click and menu.
    spent: bool,
    /// The contact that opened a menu or began a drag, while it is still down.
    opener: Option<PointerKey>,
}

thread_local! {
    static HOLD: RefCell<Hold> = RefCell::new(Hold::default());
}

fn with_hold<R>(f: impl FnOnce(&mut Hold) -> R) -> R {
    HOLD.with(|cell| f(&mut cell.borrow_mut()))
}

impl Hold {
    fn stop_timer(&mut self) {
        if let Some((id, _cb)) = self.timer.take()
            && let Some(win) = web_sys::window()
        {
            win.clear_timeout_with_handle(id);
        }
    }

    fn drop_contact(&mut self) {
        self.stop_timer();
        self.contact = None;
        self.press = None;
    }

    /// Hand the contact to the gesture that won it and suppress derived requests.
    fn consume(&mut self) -> Option<Contact> {
        self.stop_timer();
        let contact = self.contact.take();
        self.press = None;
        // A keyboard or post-release request has no contact, and no trailing events.
        self.spent = contact.is_some();
        self.opener = contact.map(|c| c.key);
        contact
    }
}

/// Keep the emitter alive only as long as its root pointer listener. Both the
/// plugin and core menu paths take the press through the same handoff.
pub(super) struct PressSink {
    root: web_sys::Element,
    sinks: EventSinks,
}

impl PressSink {
    pub(super) fn new(root: &web_sys::Element, sinks: &EventSinks) -> Rc<Self> {
        Rc::new(Self { root: root.clone(), sinks: sinks.clone() })
    }

    pub(super) fn track(self: &Rc<Self>, sample: &super::Sample, node: NodeId) {
        let Some(kind) = PointerType::try_from_u8(sample.pointer_type) else { return };
        let key = PointerKey::new(kind, sample.pointer_id);
        with_hold(|h| {
            // Recover from a lost release when the browser reuses a pointer id.
            h.cancelled[kind.as_u8() as usize] = None;
            h.press = Some((key, node, Rc::downgrade(self)));
        });
    }
}

fn take_for_menu() -> Option<Contact> {
    let (press, held) = with_hold(|h| (h.press.take(), h.consume()));
    let held = held?;
    if let Some((key, node, sink)) = press
        && key == held.key
        && let Some(sink) = sink.upgrade()
        && sink.sinks.state.borrow().tracker.has_active_of::<Interaction>(InteractionEvent::PointerCancel)
    {
        with_hold(|h| h.cancelled[key.kind.as_u8() as usize] = Some(key.id));
        let mut sample = super::Sample::of_contact(held, &sink.root);
        sample.buttons = 0;
        sample.emit(&sink.sinks, node, InteractionEvent::PointerCancel, EventFlags::EMPTY, None);
    }
    Some(held)
}

/// Direct DOM routing ends with cancellation. The menu's window listeners
/// continue scrubbing independently, including while they handle the release.
pub(super) fn cancelled(sample: &super::Sample, terminal: bool) -> bool {
    with_hold(|h| {
        let slot = &mut h.cancelled[sample.pointer_type as usize];
        let cancelled = *slot == Some(sample.pointer_id);
        if cancelled && terminal {
            *slot = None;
        }
        cancelled
    })
}

/// A gesture acquired the held contact after the press. Suppress both menu sources.
pub(super) fn claimed(key: PointerKey) {
    with_hold(|h| {
        if h.contact.is_some_and(|c| c.key == key) {
            let _ = h.consume();
        }
    });
}

/// Runs `open` once the held contact rested for the long-press time.
fn start_long_press(open: impl Fn() + 'static) {
    let cb = Closure::<dyn FnMut()>::new(open);
    if let Some(win) = web_sys::window()
        && let Ok(id) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            LONG_PRESS_MS as i32,
        )
    {
        with_hold(|h| h.timer = Some((id, cb)));
    }
}

/// Browsers send a `contextmenu` with no pointer type and no pressed button for the context-menu
/// key; `Ctrl`-click on macOS keeps the `mouse` type.
fn contextmenu_source(ev: &web_sys::Event) -> MenuSource {
    let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
        return MenuSource::default();
    };
    let input = match pe.pointer_type().as_str() {
        "touch" | "pen" => MenuInput::Touch,
        "" if pe.button() != 2 => MenuInput::Keyboard,
        _ => MenuInput::Pointer,
    };
    // The modifiers of `Shift+F10` belong to the key and say nothing about the menu.
    let input_flags = match input {
        MenuInput::Keyboard => EventFlags::EMPTY,
        _ => EventFlags::from_modifiers(pe.meta_key(), pe.ctrl_key(), pe.shift_key(), pe.alt_key(), false),
    };
    MenuSource { input, pointer_type: super::pointer_type_code(pe), input_flags }
}

/// Asks `trigger` what such a request on an element is for (`None`: nobody takes it, so the browser
/// does) and hands every request to `open`, until the guards drop.
pub fn attach_menu_requests<T: 'static>(
    root: &web_sys::Element,
    trigger: impl Fn(&web_sys::Element, MenuInput) -> Option<T> + 'static,
    open: impl Fn(&T, MenuRequest) + 'static,
) -> Vec<DomListenerGuard> {
    let (trigger, open) = (Rc::new(trigger), Rc::new(open));
    let mut guards = Vec::with_capacity(12);
    let mut listen = |target: web_sys::EventTarget, name: &'static str, capture: bool, cb: Box<dyn Fn(web_sys::Event)>| {
        guards.push(DomListenerGuard::attach(target, name, capture, Closure::wrap(cb)));
    };

    let (trigger_of, open_at) = (Rc::clone(&trigger), Rc::clone(&open));
    listen(root.clone().into(), "contextmenu", false, Box::new(move |ev| {
        if is_scrubbing() || with_hold(|h| h.spent) {
            ev.prevent_default();
            return;
        }
        let source = contextmenu_source(&ev);
        let Some(target) = target_to_element(ev.target()).and_then(|el| trigger_of(&el, source.input)) else { return };
        ev.prevent_default();
        let at = ev
            .dyn_ref::<web_sys::MouseEvent>()
            .map_or([16.0, 16.0], |m| [m.client_x() as f32, m.client_y() as f32]);
        open_at(&target, MenuRequest { at, source, held: take_for_menu() });
    }));

    listen(root.clone().into(), "pointerdown", false, Box::new(move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let contact = Contact::of(pe);
        let mouse = contact.key.kind == PointerType::Mouse;
        let requests_menu = pe.button() == 2 || (pe.button() == 0 && pe.ctrl_key());
        if !pe.is_primary() || (if mouse { !requests_menu } else { pe.button() != 0 }) || with_hold(|h| h.spent || h.contact.is_some()) {
            return;
        }
        let input = if mouse { MenuInput::Pointer } else { MenuInput::Touch };
        let Some(el) = target_to_element(ev.target()).filter(|el| trigger(el, input).is_some()) else { return };
        with_hold(|h| (h.contact, h.down) = (Some(contact), contact.at));
        // The browser turns a mouse button into `contextmenu`; only touch and pen long-press.
        if !mouse {
            // Weak: the timer does not outlive the guards, and asks again who is a trigger by then.
            let (trigger, open) = (Rc::downgrade(&trigger), Rc::downgrade(&open));
            start_long_press(move || {
                let target = trigger.upgrade().filter(|_| el.is_connected()).and_then(|trigger| trigger(&el, MenuInput::Touch));
                let (Some(target), Some(open)) = (target, open.upgrade()) else {
                    return with_hold(Hold::drop_contact);
                };
                if let Some(held) = take_for_menu() {
                    let source = MenuSource {
                        input: MenuInput::Touch,
                        pointer_type: held.key.kind.as_u8(),
                        input_flags: EventFlags::EMPTY,
                    };
                    open(&target, MenuRequest { at: held.at, source, held: Some(held) });
                }
            });
        }
    }));

    listen(root.clone().into(), "pointermove", false, Box::new(|ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        with_hold(|h| {
            let now = Contact::of(pe);
            let Some(held) = h.contact.as_mut().filter(|c| c.key == now.key) else { return };
            held.at = now.at;
            let (dx, dy) = (now.at[0] - h.down[0], now.at[1] - h.down[1]);
            let slop = TOUCH_SLOP_DP as f32;
            if h.timer.is_some() && dx * dx + dy * dy > slop * slop {
                h.drop_contact();
            }
        });
    }));

    // Root touch listeners are non-passive and present before the gesture starts, so the browser
    // asks before it scrolls: a scrubbing finger must never turn into a pan (`pointercancel`).
    for name in ["touchmove", "touchend"] {
        listen(root.clone().into(), name, false, Box::new(|ev| {
            if ev.cancelable() && (is_scrubbing() || with_hold(|h| h.spent)) {
                ev.prevent_default();
            }
        }));
    }
    // Holding text must not start a selection instead of the menu.
    listen(root.clone().into(), "selectstart", false, Box::new(|ev| {
        if is_scrubbing() || with_hold(|h| h.timer.is_some()) {
            ev.prevent_default();
        }
    }));

    let Some(win) = web_sys::window() else { return guards };
    let win: web_sys::EventTarget = win.into();
    for name in ["pointerup", "pointercancel"] {
        listen(win.clone(), name, true, Box::new(|ev| {
            let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
            let key = Contact::of(pe).key;
            with_hold(|h| {
                h.opener.take_if(|opener| *opener == key);
                if h.contact.is_some_and(|c| c.key == key) {
                    h.drop_contact();
                }
            });
        }));
    }
    // A new gesture. It starts here, before any root listener: a second finger is no long press.
    listen(win.clone(), "pointerdown", true, Box::new(|_| {
        with_hold(|h| {
            h.drop_contact();
            (h.spent, h.opener) = (false, None);
        });
    }));
    // A key may ask for the next menu, but it does not end a gesture whose contact is still down.
    listen(win.clone(), "keydown", true, Box::new(|_| with_hold(|h| h.spent &= h.opener.is_some())));
    // The click a browser derives from the opening gesture. Scripted clicks (the scrub's own
    // activation) and keyboard clicks are not.
    listen(win, "click", true, Box::new(|ev| {
        if derived_click(&ev) && with_hold(|h| h.spent) {
            ev.prevent_default();
            ev.stop_propagation();
        }
    }));
    guards
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{SharedCaptures, apply_capture_request};
    use crate::events::WebEventState;
    use nativeview_abi::NodeId;
    use nativeview_engine::tracker::PointerCaptureRequest;
    use wasm_bindgen::JsValue;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn only_a_successful_claim_of_the_held_touch_disarms_its_menu() {
        let doc = web_sys::window().and_then(|w| w.document()).expect("browser");
        let el = doc.create_element("div").expect("card");
        let node = NodeId::new(2, 0);
        el.set_attribute("data-nv-id", &node.raw().to_string()).expect("owned card");
        let captures = SharedCaptures::default();
        let state = WebEventState::default();
        let claim = |key, after_down| apply_capture_request(
            &captures, &el, &state, Some(&el), PointerCaptureRequest { key, node, capture: true, after_down },
        );
        let arm = |key| {
            with_hold(|h| {
                h.drop_contact();
                h.contact = Some(Contact { key, at: [10., 20.] });
            });
            start_long_press(|| {});
        };
        let pending = || with_hold(|h| h.timer.is_some() && h.contact.is_some());
        let touch = PointerKey::new(PointerType::Touch, 41);
        arm(touch);
        claim(touch, true);
        assert!(pending(), "the browser refused capture for an inactive pointer");
        // Synthetic contacts cannot own DOM capture. Supply only the browser's success response.
        let accept = Closure::<dyn FnMut(i32)>::new(|_| {});
        js_sys::Reflect::set(&el, &JsValue::from_str("setPointerCapture"), accept.as_ref()).expect("capture");
        claim(PointerKey::new(PointerType::Touch, 42), true);
        assert!(pending(), "another finger");
        let pen = PointerKey::new(PointerType::Pen, 41);
        arm(pen);
        claim(pen, false);
        assert!(pending(), "a resting pen can still open its menu");
        claim(pen, true);
        assert!(!pending(), "the pen started dragging");
        arm(touch);
        claim(touch, false);
        assert!(pending(), "capture during the press is not a drag");
        claim(touch, true);
        let stopped = with_hold(|h| h.timer.is_none() && h.contact.is_none() && h.spent);
        with_hold(|h| {
            h.drop_contact();
            *h = Hold::default();
        });
        assert!(stopped, "neither the deadline nor a browser contextmenu may take the drag");
    }
}
