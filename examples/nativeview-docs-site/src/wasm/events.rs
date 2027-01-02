//! Browser listeners of the hydrated docs session: same-origin link clicks (SPA navigation),
//! Back / Forward (`popstate`), viewport resizes and the return of the network. [`DocsListeners`] removes them on drop.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nativeview_docs::DocsViewport;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::use_trait_store;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use super::chrome::{device_pixel_ratio, measure_browser_viewport};
use super::pump::{schedule_session_repaint, schedule_session_retry};
use super::{DOCS_SURFACE_ID, DocsWebSession};

impl DocsWebSession {
    pub(super) fn sync_viewport_traits(&self, vp: DocsViewport) -> bool {
        let rt = self.app.surface().runtime();
        self.app.surface().run_in_runtime(|| {
            let Some(store) = use_trait_store() else {
                return false;
            };
            store.update_viewport(vp.width, vp.height).any_changed() && rt.has_dirty_work()
        })
    }
}

/// The installed DOM listeners; dropping them unregisters each one.
pub(super) struct DocsListeners {
    container: web_sys::Element,
    link_interceptor: Closure<dyn FnMut(web_sys::MouseEvent)>,
    resize_listener: Closure<dyn FnMut(web_sys::Event)>,
    online_listener: Closure<dyn FnMut()>,
}

impl Drop for DocsListeners {
    fn drop(&mut self) {
        let _ = self.container.remove_event_listener_with_callback_and_bool(
            "click",
            self.link_interceptor.as_ref().unchecked_ref(),
            true,
        );
        if let Some(window) = web_sys::window() {
            let _ = window.remove_event_listener_with_callback(
                "resize",
                self.resize_listener.as_ref().unchecked_ref(),
            );
            let _ = window.remove_event_listener_with_callback(
                "online",
                self.online_listener.as_ref().unchecked_ref(),
            );
        }
    }
}

/// Back / Forward: restores the active entry now, or on the next timer while the session is busy
/// (a `popstate` during a pump or repaint must never be dropped).
fn restore_history_entry_soon(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    let Ok(mut guard) = strong.try_borrow_mut() else {
        schedule_session_retry(session, restore_history_entry_soon);
        return;
    };
    if let Err(err) = guard.restore_history_entry() {
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "[nativeview-docs-site popstate] {err}"
        )));
    }
}

fn load_failures_again(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    let Ok(guard) = strong.try_borrow() else {
        schedule_session_retry(session, load_failures_again);
        return;
    };
    guard.fetches.forget_failures();
    let _ = guard.host.state_handle().write_with(|s| s.retry_failed_loads());
    drop(guard);
    schedule_session_repaint(session);
}

/// Installs the session's listeners on `container` and `window`.
pub(super) fn install(
    session: &Rc<RefCell<DocsWebSession>>,
    window: &web_sys::Window,
    container: &web_sys::Element,
) -> DocsListeners {
    // Intercept same-origin internal `<a href>` clicks so the reactive router navigates via pushState.
    let session_links = Rc::downgrade(session);
    let link_interceptor = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(
        move |ev: web_sys::MouseEvent| {
            let Some(session_links) = session_links.upgrade() else {
                return;
            };
            let Some(target_el) = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .or_else(|| {
                    ev.target()
                        .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                        .and_then(|n| n.parent_element())
                })
            else {
                return;
            };
            let Ok(Some(anchor)) = target_el.closest("a[href]") else {
                return;
            };
            let Some(href) = anchor.get_attribute("href") else {
                return;
            };
            if anchor.get_attribute("data-nv-hard-nav").as_deref() == Some("true")
                || anchor.has_attribute("download")
            {
                return;
            }
            let link_target = anchor.get_attribute("target");
            let intercepted = session_links
                .borrow()
                .history
                .should_intercept_link_click(
                    &href,
                    ev.ctrl_key(),
                    ev.meta_key(),
                    ev.shift_key(),
                    ev.alt_key(),
                    ev.button(),
                    link_target.as_deref(),
                );
            if intercepted.is_some() {
                ev.prevent_default();
            }
        },
    );
    let _ = container.add_event_listener_with_callback_and_bool(
        "click",
        link_interceptor.as_ref().unchecked_ref(),
        true,
    );

    // Responsive viewport resize handler (CSS `@media` adapts layout with zero rebuilds).
    let session_resize = Rc::downgrade(session);
    let container_resize = container.clone();
    let resize_listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Some(win) = web_sys::window()
            && let Some(session_resize) = session_resize.upgrade()
            && let Ok(mut s) = session_resize.try_borrow_mut()
        {
            let next_vp = measure_browser_viewport(&win, &container_resize);
            if next_vp != s.viewport {
                s.viewport = next_vp;
                s.host.state_handle().set_viewport(next_vp.width, next_vp.height);
                s.backend.set_viewport(
                    DOCS_SURFACE_ID,
                    Viewport {
                        width: next_vp.width,
                        height: next_vp.height,
                        scale_factor: device_pixel_ratio(),
                    },
                );
                if s.sync_viewport_traits(next_vp) {
                    let _ = s.render_next_frame();
                }
                let _ = s.sync_dom_scroll_spy_metrics();
            }
        }
    });
    let _ = window.add_event_listener_with_callback(
        "resize",
        resize_listener.as_ref().unchecked_ref(),
    );

    // The network is back: what failed without it is loaded again.
    let session_online = Rc::downgrade(session);
    let online_listener = Closure::<dyn FnMut()>::new(move || load_failures_again(session_online.clone()));
    let _ = window.add_event_listener_with_callback("online", online_listener.as_ref().unchecked_ref());

    // Browser Back / Forward.
    let session_pop = Rc::downgrade(session);
    let _ = session
        .borrow_mut()
        .history
        .backend_mut()
        .register_popstate(move || restore_history_entry_soon(session_pop.clone()));

    DocsListeners { container: container.clone(), link_interceptor, resize_listener, online_listener }
}
