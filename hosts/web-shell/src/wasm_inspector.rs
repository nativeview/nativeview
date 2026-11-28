//! Browser `wasm32` Visual Layout Inspector controller methods & `F12` / `Cmd|Ctrl+Shift+I`
//! global keyboard shortcut for [`WebAppController`].

use std::cell::RefCell;
use std::rc::Weak;

use nve_backend_web::InspectorFlags;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::session::WebAppSession;
use crate::wasm_api::WebAppController;

/// RAII listener detaching the global `F12` / `Cmd|Ctrl+Shift+I` inspector toggle on unmount.
pub(crate) struct InspectorShortcutGuard {
    window: web_sys::Window,
    cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
}

impl Drop for InspectorShortcutGuard {
    fn drop(&mut self) {
        let _ = self.window.remove_event_listener_with_callback(
            "keydown",
            self.cb.as_ref().unchecked_ref(),
        );
    }
}

pub(crate) fn install_inspector_shortcut(
    window: &web_sys::Window,
    session: Weak<RefCell<WebAppSession>>,
) -> Option<InspectorShortcutGuard> {
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        let key = ev.key();
        let is_f12 = key == "F12" && !ev.ctrl_key() && !ev.meta_key() && !ev.alt_key();
        let is_mod_shift_i = (ev.meta_key() || ev.ctrl_key())
            && ev.shift_key()
            && !ev.alt_key()
            && key.eq_ignore_ascii_case("i");
        if !is_f12 && !is_mod_shift_i {
            return;
        }
        if let Some(session_rc) = session.upgrade()
            && let Ok(mut guard) = session_rc.try_borrow_mut()
        {
            ev.prevent_default();
            let _ = guard.backend_mut().toggle_inspector();
        }
    });
    window
        .add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref())
        .ok()?;
    Some(InspectorShortcutGuard {
        window: window.clone(),
        cb,
    })
}

#[wasm_bindgen]
impl WebAppController {
    /// Returns the active Visual Layout Inspector bitmask (`0` when disabled).
    pub fn inspector_flags(&self) -> u8 {
        self.session.borrow().backend().inspector_flags().bits()
    }

    /// Sets the Visual Layout Inspector [`InspectorFlags`] bitmask (`0` disables & removes the
    /// isolated ShadowRoot host from `document.body`). Returns the resulting active bitmask.
    pub fn set_inspector_flags(&self, flags: u8) -> u8 {
        let mut session = self.session.borrow_mut();
        let next = InspectorFlags::from_bits_truncate(flags);
        session.backend_mut().set_inspector_flags(next);
        session.backend().inspector_flags().bits()
    }

    /// Toggles the Visual Layout Inspector between `ALL` (`0x1F`) and `NONE` (`0`).
    pub fn toggle_inspector(&self) -> u8 {
        self.session
            .borrow_mut()
            .backend_mut()
            .toggle_inspector()
            .bits()
    }
}
