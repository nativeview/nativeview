//! Surface-scoped browser `F12` / `Cmd|Ctrl+Shift+I` Visual Layout Inspector toggle shortcut
//! (`InspectorShortcutGuard`), guarded by [`nativeview_backend_web::document_host::MOUNT_ROOT_SELECTOR`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_inspector::InspectorFlags;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// RAII listener detaching the `F12` / `Cmd|Ctrl+Shift+I` inspector toggle shortcut on drop.
pub struct InspectorShortcutGuard {
    window: web_sys::Window,
    cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
}

impl Drop for InspectorShortcutGuard {
    fn drop(&mut self) {
        let _ = self
            .window
            .remove_event_listener_with_callback("keydown", self.cb.as_ref().unchecked_ref());
    }
}

fn event_belongs_to_other_surface(
    ev: &web_sys::KeyboardEvent,
    mount_root: &web_sys::Element,
) -> bool {
    let other_root = |el: web_sys::Element| {
        el.closest(nativeview_backend_web::document_host::MOUNT_ROOT_SELECTOR)
            .ok()
            .flatten()
            .is_some_and(|root| root != *mount_root)
    };
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(other_root)
        || mount_root
            .owner_document()
            .and_then(|d| d.active_element())
            .is_some_and(other_root)
}

/// Installs a surface-scoped `F12` / `Cmd|Ctrl+Shift+I` listener on `window` that calls
/// `on_toggle()` only when the event targets `mount_root` (or the outer document when no other
/// `[data-nv-root]` owns the event or active element) and `suspended` is `false`.
pub fn install_inspector_shortcut<F>(
    window: &web_sys::Window,
    mount_root: &web_sys::Element,
    suspended: Rc<Cell<bool>>,
    on_toggle: F,
) -> Option<InspectorShortcutGuard>
where
    F: Fn() -> bool + 'static,
{
    let root = mount_root.clone();
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        if suspended.get() || ev.repeat() || ev.is_composing() {
            return;
        }
        let mods = nativeview_abi::EventFlags::from_modifiers(
            ev.meta_key(),
            ev.ctrl_key(),
            ev.shift_key(),
            ev.alt_key(),
            false,
        );
        if !InspectorFlags::is_toggle_shortcut(&ev.key(), &ev.code(), mods)
            || event_belongs_to_other_surface(&ev, &root)
        {
            return;
        }
        if on_toggle() {
            ev.prevent_default();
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
