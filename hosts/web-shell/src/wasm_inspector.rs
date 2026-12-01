//! Browser `wasm32` Visual Layout Inspector controller methods, `F12` / `Cmd|Ctrl+Shift+I`
//! surface-scoped keyboard shortcut, and deferred HUD-close teardown for [`WebAppController`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nve_backend_web::microtask::enqueue_microtask;
use nve_inspector_web::{InspectorFlags, WebBackendInspectorExt};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::session::WebAppSession;
use crate::wasm_api::WebAppController;

/// RAII listener detaching the `F12` / `Cmd|Ctrl+Shift+I` inspector toggle on unmount.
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

fn event_belongs_to_other_surface(
    ev: &web_sys::KeyboardEvent,
    mount_root: &web_sys::Element,
) -> bool {
    let other_root = |el: web_sys::Element| {
        el.closest(nve_backend_web::document_host::MOUNT_ROOT_SELECTOR)
            .ok()
            .flatten()
            .is_some_and(|root| root != *mount_root)
    };
    if let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        && other_root(el)
    {
        return true;
    }
    if let Some(active) = mount_root
        .owner_document()
        .and_then(|d| d.active_element())
        && other_root(active)
    {
        return true;
    }
    false
}

/// Installs the surface-scoped `F12` / `Cmd|Ctrl+Shift+I` shortcut and registers the deferred
/// HUD `×` close hook that releases `Box<WebInspectorState>` cleanly once the click unwinds.
pub(crate) fn install_inspector_hooks(
    window: &web_sys::Window,
    mount_root: &web_sys::Element,
    session: &Rc<RefCell<WebAppSession>>,
    suspended: Rc<Cell<bool>>,
) -> Option<InspectorShortcutGuard> {
    let weak_close = Rc::downgrade(session);
    let owner_key = Rc::as_ptr(session) as usize;
    session
        .borrow_mut()
        .backend_mut()
        .set_inspector_on_close(Some(Rc::new(move || {
            let weak = weak_close.clone();
            enqueue_microtask(owner_key, move || {
                if let Some(s) = weak.upgrade()
                    && let Ok(mut guard) = s.try_borrow_mut()
                    && guard.backend().inspector_flags().is_empty()
                {
                    guard.set_inspector_flags_synced(InspectorFlags::NONE);
                }
            });
        })));

    let weak_key = Rc::downgrade(session);
    let root = mount_root.clone();
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        if suspended.get() || ev.repeat() || ev.is_composing() {
            return;
        }
        let modifiers =
            nve_abi::EventFlags::from_modifiers(ev.meta_key(), ev.ctrl_key(), ev.shift_key(), ev.alt_key(), false);
        if !InspectorFlags::is_toggle_shortcut(&ev.key(), &ev.code(), modifiers)
            || event_belongs_to_other_surface(&ev, &root)
        {
            return;
        }
        if let Some(session_rc) = weak_key.upgrade()
            && let Ok(mut guard) = session_rc.try_borrow_mut()
        {
            ev.prevent_default();
            let _ = guard.toggle_inspector_synced();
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
        session.set_inspector_flags_synced(next).bits()
    }

    /// Toggles the Visual Layout Inspector between `ALL` (`0x1F`) and `NONE` (`0`).
    pub fn toggle_inspector(&self) -> u8 {
        self.session.borrow_mut().toggle_inspector_synced().bits()
    }

    /// Dev/E2E-only probe invoking `WebBackend::set_inspector_flags` directly (no `NodeStore`
    /// argument) to exercise the live-element fallback path.
    #[cfg(feature = "dev")]
    pub fn debug_set_inspector_flags_no_store(&self, flags: u8) -> u8 {
        let mut session = self.session.borrow_mut();
        let next = InspectorFlags::from_bits_truncate(flags);
        session.backend_mut().set_inspector_flags(next);
        session.backend().inspector_flags().bits()
    }
}
