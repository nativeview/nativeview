//! Browser `wasm32` DOM iframe binding and lazy `window` `"message"` listener for `nve-webview-web`.
//!
//! All `!Send` `web_sys::HtmlIFrameElement` handles and `wasm-bindgen` closures stay inside
//! `thread_local!` maps keyed by `registry_id` (zero `unsafe impl Send`, strict multi-surface
//! isolation `[INV:web-multi-surface-isolation]`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use nve_abi::NveModStatus;
use nve_webview::{
    clamp_message_body, emit_web_view_error, emit_web_view_load_end, emit_web_view_message,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::registry::{should_apply_iframe_src, WebWebViewRegistry};

struct MountedIframe {
    iframe: web_sys::HtmlIFrameElement,
    load_cb: Closure<dyn FnMut(web_sys::Event)>,
    error_cb: Closure<dyn FnMut(web_sys::Event)>,
}

impl MountedIframe {
    fn detach_listeners(&self) {
        let target: &web_sys::EventTarget = self.iframe.as_ref();
        let _ = target.remove_event_listener_with_callback(
            "load",
            self.load_cb.as_ref().unchecked_ref(),
        );
        let _ = target.remove_event_listener_with_callback(
            "error",
            self.error_cb.as_ref().unchecked_ref(),
        );
    }
}

struct RegistryDomState {
    registry: Arc<WebWebViewRegistry>,
    iframes: HashMap<u32, MountedIframe>,
    message_listener: Option<Closure<dyn FnMut(web_sys::MessageEvent)>>,
}

impl RegistryDomState {
    fn new(registry: Arc<WebWebViewRegistry>) -> Self {
        Self {
            registry,
            iframes: HashMap::new(),
            message_listener: None,
        }
    }

    fn ensure_message_listener(&mut self) {
        if self.message_listener.is_some() || self.registry.session_count() == 0 {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let reg_id = self.registry.registry_id();
        let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |ev: web_sys::MessageEvent| {
                dispatch_window_message(reg_id, &ev);
            },
        );
        let _ = window.add_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
        self.message_listener = Some(cb);
    }

    fn detach_message_listener_if_idle(&mut self) {
        if self.registry.session_count() > 0 {
            return;
        }
        self.detach_message_listener();
    }

    fn detach_message_listener(&mut self) {
        if let Some(cb) = self.message_listener.take()
            && let Some(window) = web_sys::window()
        {
            let _ = window
                .remove_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
        }
    }
}

thread_local! {
    static DOM_STATES: RefCell<HashMap<u64, RegistryDomState>> = RefCell::new(HashMap::new());
}

fn dispatch_window_message(registry_id: u64, ev: &web_sys::MessageEvent) {
    let source = js_sys::Reflect::get(ev.as_ref(), &JsValue::from_str("source"))
        .ok()
        .filter(|v| !v.is_null() && !v.is_undefined());
    let Some(source) = source else {
        return;
    };
    let matched = DOM_STATES.with(|states| {
        let borrow = states.borrow();
        let st = borrow.get(&registry_id)?;
        for (&sid, mounted) in &st.iframes {
            if let Some(win) = mounted.iframe.content_window()
                && js_sys::Object::is(win.as_ref(), &source)
            {
                let sink = st.registry.event_sink()?;
                let owner = st.registry.session_owner(sid)?;
                return Some((sink, owner, sid));
            }
        }
        None
    });
    let Some((sink, owner, session_id)) = matched else {
        return;
    };
    let data = ev.data();
    let body = if let Some(s) = data.as_string() {
        s
    } else if let Ok(json) = js_sys::JSON::stringify(&data) {
        json.as_string().unwrap_or_default()
    } else {
        String::new()
    };
    let bounded = clamp_message_body(&body);
    let _ = emit_web_view_message(sink, owner, session_id, bounded);
}

pub(crate) fn on_sessions_changed(registry: &Arc<WebWebViewRegistry>) {
    let reg_id = registry.registry_id();
    let count = registry.session_count();
    DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        if count > 0 {
            let st = map
                .entry(reg_id)
                .or_insert_with(|| RegistryDomState::new(Arc::clone(registry)));
            st.ensure_message_listener();
        } else if let Some(st) = map.get_mut(&reg_id) {
            st.detach_message_listener_if_idle();
            if st.iframes.is_empty() && st.message_listener.is_none() {
                map.remove(&reg_id);
            }
        }
    });
}

pub(crate) fn sync_iframe(
    registry: &Arc<WebWebViewRegistry>,
    session_id: u32,
    el: &web_sys::Element,
    desired_url: &str,
    desired_srcdoc: Option<&str>,
) {
    let Ok(iframe) = el.clone().dyn_into::<web_sys::HtmlIFrameElement>() else {
        return;
    };
    let reg_id = registry.registry_id();
    let reg_for_load = Arc::clone(registry);
    let reg_for_err = Arc::clone(registry);
    DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        let st = map
            .entry(reg_id)
            .or_insert_with(|| RegistryDomState::new(Arc::clone(registry)));
        st.ensure_message_listener();

        let already_same = st
            .iframes
            .get(&session_id)
            .is_some_and(|m| m.iframe.is_same_node(Some(iframe.as_ref())));
        if !already_same {
            if let Some(prev) = st.iframes.remove(&session_id) {
                prev.detach_listeners();
            }
            let load_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev| {
                if let Some((owner, url)) = reg_for_load.mark_load_finished(session_id)
                    && let Some(sink) = reg_for_load.event_sink()
                {
                    let _ = emit_web_view_load_end(sink, owner, session_id, &url, false, false);
                }
            });
            let error_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev| {
                if let Some(owner) = reg_for_err.session_owner(session_id)
                    && let Some(sink) = reg_for_err.event_sink()
                {
                    let _ = emit_web_view_error(
                        sink,
                        owner,
                        session_id,
                        -1,
                        "iframe failed to load",
                    );
                }
            });
            let target: &web_sys::EventTarget = iframe.as_ref();
            let _ =
                target.add_event_listener_with_callback("load", load_cb.as_ref().unchecked_ref());
            let _ = target
                .add_event_listener_with_callback("error", error_cb.as_ref().unchecked_ref());
            st.iframes.insert(
                session_id,
                MountedIframe {
                    iframe: iframe.clone(),
                    load_cb,
                    error_cb,
                },
            );
        }

        if let Some(html) = desired_srcdoc {
            if iframe.get_attribute("srcdoc").as_deref() != Some(html) {
                let _ = iframe.set_attribute("srcdoc", html);
            }
        } else {
            if iframe.has_attribute("srcdoc") {
                let _ = iframe.remove_attribute("srcdoc");
            }
            let existing = iframe.get_attribute("src");
            if should_apply_iframe_src(existing.as_deref(), desired_url) {
                let _ = iframe.set_attribute("src", desired_url);
            }
        }
    });
}

pub(crate) fn navigate_mounted(registry_id: u64, session_id: u32, url: &str) {
    DOM_STATES.with(|states| {
        if let Some(st) = states.borrow().get(&registry_id)
            && let Some(m) = st.iframes.get(&session_id)
        {
            if m.iframe.has_attribute("srcdoc") {
                let _ = m.iframe.remove_attribute("srcdoc");
            }
            let _ = m.iframe.set_attribute("src", url);
        }
    });
}

pub(crate) fn load_html_mounted(registry_id: u64, session_id: u32, html: &str) {
    DOM_STATES.with(|states| {
        if let Some(st) = states.borrow().get(&registry_id)
            && let Some(m) = st.iframes.get(&session_id)
        {
            let _ = m.iframe.set_attribute("srcdoc", html);
        }
    });
}

pub(crate) fn reload_mounted(registry_id: u64, session_id: u32, desired_url: &str, srcdoc: Option<&str>) {
    DOM_STATES.with(|states| {
        if let Some(st) = states.borrow().get(&registry_id)
            && let Some(m) = st.iframes.get(&session_id)
        {
            if let Some(html) = srcdoc {
                let _ = m.iframe.set_attribute("srcdoc", html);
            } else if !desired_url.is_empty() {
                let _ = m.iframe.set_attribute("src", desired_url);
            }
        }
    });
}

pub(crate) fn post_message_mounted(
    registry_id: u64,
    session_id: u32,
    message: &str,
) -> Result<(), NveModStatus> {
    DOM_STATES.with(|states| {
        let borrow = states.borrow();
        let Some(st) = borrow.get(&registry_id) else {
            return Err(NveModStatus::NotFound);
        };
        let Some(m) = st.iframes.get(&session_id) else {
            return Err(NveModStatus::NotFound);
        };
        let Some(win) = m.iframe.content_window() else {
            return Err(NveModStatus::NotFound);
        };
        win.post_message(&JsValue::from_str(message), "*")
            .map_err(|_| NveModStatus::InternalError)
    })
}

pub(crate) fn detach_session_iframe(registry_id: u64, session_id: u32) {
    DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        if let Some(st) = map.get_mut(&registry_id) {
            if let Some(prev) = st.iframes.remove(&session_id) {
                prev.detach_listeners();
            }
            st.detach_message_listener_if_idle();
            if st.iframes.is_empty() && st.message_listener.is_none() {
                map.remove(&registry_id);
            }
        }
    });
}

pub(crate) fn teardown_registry(registry_id: u64) {
    DOM_STATES.with(|states| {
        if let Some(mut st) = states.borrow_mut().remove(&registry_id) {
            for (_, mounted) in st.iframes.drain() {
                mounted.detach_listeners();
            }
            st.detach_message_listener();
        }
    });
}

pub(crate) fn active_message_listener_count() -> usize {
    DOM_STATES.with(|states| {
        states
            .borrow()
            .values()
            .filter(|st| st.message_listener.is_some())
            .count()
    })
}
