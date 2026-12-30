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
    timer: Option<(i32, Closure<dyn FnMut()>)>,
    /// The gesture opened a menu: the `click` or `contextmenu` the browser still derives from it
    /// is not a second request.
    spent: bool,
    /// The contact that opened the menu, while it is still down.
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
    }

    /// The held contact, handed over to the menu it opens.
    fn open(&mut self) -> Option<Contact> {
        self.stop_timer();
        let contact = self.contact.take();
        // A keyboard or post-release request has no contact, and no trailing events.
        self.spent = contact.is_some();
        self.opener = contact.map(|c| c.key);
        contact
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
        open_at(&target, MenuRequest { at, input: contextmenu_input(&ev), held: with_hold(Hold::open) });
    }));

    listen(root.clone().into(), "pointerdown", false, Box::new(move |ev| {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
        let contact = Contact::of(pe);
        let mouse = contact.key.kind == PointerType::Mouse;
        let requests_menu = pe.button() == 2 || (pe.button() == 0 && pe.ctrl_key());
        if !pe.is_primary() || (if mouse { !requests_menu } else { pe.button() != 0 }) || with_hold(|h| h.contact.is_some()) {
            return;
        }
        let Some(el) = target_to_element(ev.target()).filter(|el| trigger(el).is_some()) else { return };
        with_hold(|h| (h.contact, h.down) = (Some(contact), contact.at));
        // The browser turns a mouse button into `contextmenu`; only touch and pen long-press.
        if !mouse {
            // Weak: the timer does not outlive the guards, and asks again who is a trigger by then.
            let (trigger, open) = (Rc::downgrade(&trigger), Rc::downgrade(&open));
            start_long_press(move || {
                let target = trigger.upgrade().filter(|_| el.is_connected()).and_then(|trigger| trigger(&el));
                let (Some(target), Some(open)) = (target, open.upgrade()) else {
                    return with_hold(Hold::drop_contact);
                };
                if let Some(held) = with_hold(Hold::open) {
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
