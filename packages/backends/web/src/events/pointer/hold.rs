//! Context-menu requests of one surface: the browser's `contextmenu` (secondary button, keyboard,
//! Chromium's own touch long press) and a touch / pen long press of our own, because Safari on iOS
//! sends no `contextmenu`. Every menu a surface can open asks through here (core `ContextMenu`
//! listeners, the `nv.context_menu` plugin), so one gesture makes one request.
//!
//! The contact that made a request may go on scrubbing the menu it opened ([`super::scrub`]): from
//! the request on, the browser must neither pan with it nor derive a second request or a click.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::runtime::{LONG_PRESS_MS, TOUCH_SLOP_DP};
use nativeview_engine::tracker::{PointerKey, PointerType};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::scrub::{is_scrubbing, Contact};
use crate::events::{derived_click, target_to_element, DomListenerGuard, MenuInput};

/// One request for a context menu.
#[derive(Debug, Clone, Copy)]
pub struct MenuRequest {
    /// Client position of the request.
    pub at: [f32; 2],
    /// Input modality that originated the menu request.
    pub input: MenuInput,
    /// The contact that asked and is still down: it may scrub the menu it opens.
    pub held: Option<Contact>,
}

/// The pointer gesture in progress on a menu trigger.
#[derive(Default)]
struct Hold {
    /// The contact held down on a trigger (touch, pen, or the button that requests a menu).
    contact: Option<Contact>,
    /// Where it went down.
    down: [f32; 2],
    /// The DOM event's phase distinguishes a control capturing during pointerdown
    /// from a later gesture, independent of listener registration order.
    down_event: Option<web_sys::Event>,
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
        self.down_event = None;
        if let Some((id, _cb)) = self.timer.take()
            && let Some(win) = web_sys::window()
        {
            win.clear_timeout_with_handle(id);
        }
    }

    fn drop_contact(&mut self) {
        self.stop_timer();
        self.contact = None;
    }

    /// Hand the contact to the gesture that won it and suppress derived requests.
    fn consume(&mut self) -> Option<Contact> {
        self.stop_timer();
        let contact = self.contact.take();
        // A keyboard or post-release request has no contact, and no trailing events.
        self.spent = contact.is_some();
        self.opener = contact.map(|c| c.key);
        contact
    }
}

/// A drag took the held finger. Retire both the timer and the browser's derived
/// contextmenu/click. A pen may be captured on press and still open a menu.
pub(super) fn claimed(key: PointerKey) {
    if key.kind == PointerType::Touch {
        with_hold(|h| {
            if h.contact.is_some_and(|c| c.key == key)
                && h.down_event.as_ref().is_none_or(|ev| ev.event_phase() == web_sys::Event::NONE)
            {
                let _ = h.consume();
            }
        });
    }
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
fn contextmenu_input(ev: &web_sys::Event) -> MenuInput {
    let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
        return MenuInput::Pointer;
    };
    match pe.pointer_type().as_str() {
        "touch" | "pen" => MenuInput::Touch,
        "" if pe.button() != 2 => MenuInput::Keyboard,
        _ => MenuInput::Pointer,
    }
}

/// Asks `trigger` what a request on an element is for (`None`: not a menu trigger) and hands every
/// request to `open`, until the guards drop.
pub fn attach_menu_requests<T: 'static>(
    root: &web_sys::Element,
    trigger: impl Fn(&web_sys::Element) -> Option<T> + 'static,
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
        let Some(target) = target_to_element(ev.target()).and_then(|el| trigger_of(&el)) else { return };
        ev.prevent_default();
        let at = ev
            .dyn_ref::<web_sys::MouseEvent>()
            .map_or([16.0, 16.0], |m| [m.client_x() as f32, m.client_y() as f32]);
        open_at(&target, MenuRequest { at, input: contextmenu_input(&ev), held: with_hold(Hold::consume) });
    }));

    listen(root.clone().into(), "pointerdown", false, Box::new(move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let contact = Contact::of(pe);
        let mouse = contact.key.kind == PointerType::Mouse;
        let requests_menu = pe.button() == 2 || (pe.button() == 0 && pe.ctrl_key());
        if !pe.is_primary() || (if mouse { !requests_menu } else { pe.button() != 0 }) || with_hold(|h| h.spent || h.contact.is_some()) {
            return;
        }
        let Some(el) = target_to_element(ev.target()).filter(|el| trigger(el).is_some()) else { return };
        with_hold(|h| (h.contact, h.down) = (Some(contact), contact.at));
        // The browser turns a mouse button into `contextmenu`; only touch and pen long-press.
        if !mouse {
            with_hold(|h| h.down_event = Some(ev));
            // Weak: the timer does not outlive the guards, and asks again who is a trigger by then.
            let (trigger, open) = (Rc::downgrade(&trigger), Rc::downgrade(&open));
            start_long_press(move || {
                let target = trigger.upgrade().filter(|_| el.is_connected()).and_then(|trigger| trigger(&el));
                let (Some(target), Some(open)) = (target, open.upgrade()) else {
                    return with_hold(Hold::drop_contact);
                };
                if let Some(held) = with_hold(Hold::consume) {
                    open(&target, MenuRequest { at: held.at, input: MenuInput::Touch, held: Some(held) });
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
    fn claiming_touch_during_pointerdown_preserves_the_menu() {
        let doc = web_sys::window().and_then(|w| w.document()).expect("browser");
        let el = doc.create_element("div").expect("control");
        let _menu = attach_menu_requests(&el, |_| Some(()), |_, _| {});
        let key = PointerKey::new(PointerType::Touch, 21);
        let _on_down = DomListenerGuard::attach(
            el.clone().into(), "pointerdown", false, Closure::new(move |_| claimed(key)),
        );
        let ctor = js_sys::Reflect::get(&js_sys::global(), &"PointerEvent".into()).expect("PointerEvent");
        let init = js_sys::Object::new();
        for (name, value) in [("pointerId", key.id.into()), ("isPrimary", true.into()), ("pointerType", "touch".into())] {
            js_sys::Reflect::set(&init, &name.into(), &value).expect("pointer field");
        }
        let args = js_sys::Array::of2(&"pointerdown".into(), &init);
        let down = js_sys::Reflect::construct(ctor.unchecked_ref::<js_sys::Function>(), &args).expect("down");
        el.dispatch_event(down.unchecked_ref()).expect("press");
        let armed = with_hold(|h| h.timer.is_some() && h.contact.is_some_and(|c| c.key == key));
        with_hold(|h| {
            h.drop_contact();
            *h = Hold::default();
        });
        assert!(armed, "capture while dispatching down is not a drag");
    }

    #[wasm_bindgen_test]
    fn only_a_successful_claim_of_the_held_touch_disarms_its_menu() {
        let doc = web_sys::window().and_then(|w| w.document()).expect("browser");
        let el = doc.create_element("div").expect("card");
        let node = NodeId::new(2, 0);
        el.set_attribute("data-nv-id", &node.raw().to_string()).expect("owned card");
        let captures = SharedCaptures::default();
        let state = WebEventState::default();
        let claim = |key| apply_capture_request(
            &captures, &el, &state, Some(&el), PointerCaptureRequest { key, node, capture: true },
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
        claim(touch);
        assert!(pending(), "the browser refused capture for an inactive pointer");
        // Synthetic contacts cannot own DOM capture. Supply only the browser's success response.
        let accept = Closure::<dyn FnMut(i32)>::new(|_| {});
        js_sys::Reflect::set(&el, &JsValue::from_str("setPointerCapture"), accept.as_ref()).expect("capture");
        claim(PointerKey::new(PointerType::Touch, 42));
        assert!(pending(), "another finger");
        let pen = PointerKey::new(PointerType::Pen, 41);
        arm(pen);
        claim(pen);
        assert!(pending(), "a resting pen can still open its menu");
        arm(touch);
        claim(touch);
        let stopped = with_hold(|h| h.timer.is_none() && h.contact.is_none() && h.spent);
        with_hold(|h| {
            h.drop_contact();
            *h = Hold::default();
        });
        assert!(stopped, "neither the deadline nor a browser contextmenu may take the drag");
    }
}
