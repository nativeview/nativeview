//! Browser `wasm32` DOM iframe binding and lazy `window` `"message"` listener for `nativeview-webview-web`.
//!
//! All `!Send` `web_sys::HtmlIFrameElement` handles and `wasm-bindgen` closures stay inside
//! `thread_local!` maps keyed by `registry_id` (zero `unsafe impl Send`, strict multi-surface
//! isolation `[INV:web-multi-surface-isolation]`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_webview::{
    clamp_message_body, emit_web_view_error, emit_web_view_load_end, emit_web_view_load_start,
    emit_web_view_message,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::registry::{should_apply_iframe_src, WebWebViewRegistry};

struct MountedIframe {
    iframe: web_sys::HtmlIFrameElement,
    load_cb: Closure<dyn FnMut(web_sys::Event)>,
    error_cb: Closure<dyn FnMut(web_sys::Event)>,
    /// What this module last loaded into the iframe (`None`: not yet decided this mount).
    written: Option<IframeContent>,
}

/// What an iframe shows, as this module last wrote it (`srcdoc` wins over `src`, as in HTML).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IframeContent {
    Srcdoc(String),
    Src(String),
}

/// An iframe's content as the page (SSR markup) left it: read once, when the module first meets
/// the element, so an adopted frame is not reloaded ([INV:web-no-dom-readback] allows this read).
fn adopted_content(iframe: &web_sys::Element) -> Option<IframeContent> {
    iframe
        .get_attribute("srcdoc")
        .map(IframeContent::Srcdoc)
        .or_else(|| iframe.get_attribute("src").map(IframeContent::Src))
}

/// Loads `desired` into `iframe` unless it already shows it (`written`, else the adopted
/// markup); `true` when it started a navigation.
pub(crate) fn apply_content(iframe: &web_sys::Element, written: &mut Option<IframeContent>, desired: IframeContent) -> bool {
    let current = written.take().or_else(|| adopted_content(iframe));
    let changed = current.as_ref() != Some(&desired);
    if changed {
        match &desired {
            IframeContent::Srcdoc(html) => {
                let _ = iframe.set_attribute("srcdoc", html);
            }
            IframeContent::Src(url) => {
                if matches!(current, Some(IframeContent::Srcdoc(_))) {
                    let _ = iframe.remove_attribute("srcdoc");
                }
                let _ = iframe.set_attribute("src", url);
            }
        }
    }
    *written = Some(desired);
    changed
}

thread_local! {
    /// Initial-URL iframes without a session (`session_id == 0`), by (registry, node).
    static INITIAL: RefCell<HashMap<(u64, nativeview_store::NodeId), Option<IframeContent>>> = RefCell::new(HashMap::new());
}

/// Shows `url` in a session-less iframe node, writing `src` only when it changes.
pub(crate) fn sync_initial_src(registry_id: u64, node: nativeview_store::NodeId, el: &web_sys::Element, url: &str) {
    let mut written = INITIAL.with_borrow_mut(|m| m.remove(&(registry_id, node)).flatten());
    apply_content(el, &mut written, IframeContent::Src(url.to_owned()));
    INITIAL.with_borrow_mut(|m| m.insert((registry_id, node), written));
}

pub(crate) fn forget_initial_src(registry_id: u64, node: nativeview_store::NodeId) {
    INITIAL.with_borrow_mut(|m| m.remove(&(registry_id, node)));
}

/// Runs `f` on the mounted iframe's `written` state outside the `DOM_STATES` borrow (iframe
/// writes can re-enter through synchronous `load` events).
fn with_written<R>(registry_id: u64, session_id: u32, f: impl FnOnce(&mut Option<IframeContent>) -> R) -> R {
    let take = |st: &mut HashMap<u64, RegistryDomState>| {
        st.get_mut(&registry_id).and_then(|s| s.iframes.get_mut(&session_id)).and_then(|m| m.written.take())
    };
    let mut written = DOM_STATES.with(|s| take(&mut s.borrow_mut()));
    let out = f(&mut written);
    DOM_STATES.with(|s| {
        if let Some(m) = s.borrow_mut().get_mut(&registry_id).and_then(|s| s.iframes.get_mut(&session_id)) {
            m.written = written;
        }
    });
    out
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
}

thread_local! {
    static DOM_STATES: RefCell<HashMap<u64, RegistryDomState>> = RefCell::new(HashMap::new());
}

fn detach_window_message_listener(cb: Closure<dyn FnMut(web_sys::MessageEvent)>) {
    if let Some(window) = web_sys::window() {
        let _ =
            window.remove_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
    }
}

fn ensure_message_listener_attached(registry: &Arc<WebWebViewRegistry>) {
    let reg_id = registry.registry_id();
    if registry.session_count() == 0 {
        return;
    }
    let needs_listener = DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        let st = map
            .entry(reg_id)
            .or_insert_with(|| RegistryDomState::new(Arc::clone(registry)));
        st.message_listener.is_none()
    });
    if !needs_listener {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
        dispatch_window_message(reg_id, &ev);
    });
    let _ = window.add_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
    let redundant = DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        let st = map
            .entry(reg_id)
            .or_insert_with(|| RegistryDomState::new(Arc::clone(registry)));
        if st.message_listener.is_none() && st.registry.session_count() > 0 {
            st.message_listener = Some(cb);
            None
        } else {
            Some(cb)
        }
    });
    if let Some(cb) = redundant {
        detach_window_message_listener(cb);
    }
}

fn dispatch_window_message(registry_id: u64, ev: &web_sys::MessageEvent) {
    let source = js_sys::Reflect::get(ev.as_ref(), &JsValue::from_str("source"))
        .ok()
        .filter(|v| !v.is_null() && !v.is_undefined());
    let Some(source) = source else {
        return;
    };
    let snapshot = DOM_STATES.with(|states| {
        let borrow = states.borrow();
        let st = borrow.get(&registry_id)?;
        let iframes: Vec<(u32, web_sys::HtmlIFrameElement)> = st
            .iframes
            .iter()
            .map(|(&sid, m)| (sid, m.iframe.clone()))
            .collect();
        Some((Arc::clone(&st.registry), iframes))
    });
    let Some((registry, iframes)) = snapshot else {
        return;
    };
    let mut matched_sid = None;
    for (sid, iframe) in iframes {
        if let Some(win) = iframe.content_window()
            && js_sys::Object::is(win.as_ref(), &source)
        {
            matched_sid = Some(sid);
            break;
        }
    }
    let Some(session_id) = matched_sid else {
        return;
    };
    let Some(owner) = registry.session_owner(session_id) else {
        return;
    };
    if owner.is_null() {
        return;
    }
    let Some(sink) = registry.event_sink() else {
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
    if registry.session_count() > 0 {
        ensure_message_listener_attached(registry);
        return;
    }
    let removed_listener = DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        let st = map.get_mut(&reg_id)?;
        let listener = if st.registry.session_count() == 0 {
            st.message_listener.take()
        } else {
            None
        };
        if st.iframes.is_empty() && st.message_listener.is_none() {
            map.remove(&reg_id);
        }
        listener
    });
    if let Some(cb) = removed_listener {
        detach_window_message_listener(cb);
    }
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
    ensure_message_listener_attached(registry);

    let existing_iframe = cloned_iframe(reg_id, session_id);
    let already_same = existing_iframe
        .as_ref()
        .is_some_and(|prev| prev.is_same_node(Some(iframe.as_ref())));
    if !already_same {
        let reg_for_load = Arc::clone(registry);
        let reg_for_err = Arc::clone(registry);
        let load_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev| {
            if let Some((owner, url)) = reg_for_load.mark_load_finished(session_id)
                && !owner.is_null()
                && let Some(sink) = reg_for_load.event_sink()
            {
                let _ = emit_web_view_load_end(sink, owner, session_id, &url, false, false);
            }
        });
        let error_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev| {
            if let Some(owner) = reg_for_err.mark_load_failed(session_id)
                && !owner.is_null()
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
        let _ = target.add_event_listener_with_callback("load", load_cb.as_ref().unchecked_ref());
        let _ = target.add_event_listener_with_callback("error", error_cb.as_ref().unchecked_ref());

        let prev = DOM_STATES.with(|states| {
            let mut map = states.borrow_mut();
            let st = map
                .entry(reg_id)
                .or_insert_with(|| RegistryDomState::new(Arc::clone(registry)));
            st.iframes.insert(
                session_id,
                MountedIframe {
                    iframe: iframe.clone(),
                    load_cb,
                    error_cb,
                    written: None,
                },
            )
        });
        if let Some(prev) = prev {
            prev.detach_listeners();
        }
    }

    // Mutate DOM attributes strictly AFTER dropping the `DOM_STATES` borrow so synchronous
    // `load` events (e.g. `about:blank`) re-entering `WebWebView` can never trigger RefCell panic.
    let desired = match desired_srcdoc {
        Some(html) => Some(IframeContent::Srcdoc(html.to_owned())),
        None => should_apply_iframe_src(None, desired_url).then(|| IframeContent::Src(desired_url.to_owned())),
    };
    let started_nav = desired.is_some_and(|d| with_written(reg_id, session_id, |w| apply_content(el, w, d)));
    if started_nav
        && let Some((owner, url)) = registry.mark_load_started(session_id)
        && !owner.is_null()
        && let Some(sink) = registry.event_sink()
    {
        let _ = emit_web_view_load_start(sink, owner, session_id, &url);
    }
}

fn cloned_iframe(registry_id: u64, session_id: u32) -> Option<web_sys::HtmlIFrameElement> {
    DOM_STATES.with(|states| {
        states
            .borrow()
            .get(&registry_id)
            .and_then(|st| st.iframes.get(&session_id))
            .map(|m| m.iframe.clone())
    })
}

pub(crate) fn navigate_mounted(registry_id: u64, session_id: u32, url: &str) {
    let Some(iframe) = cloned_iframe(registry_id, session_id) else {
        return;
    };
    let _ = iframe.remove_attribute("srcdoc");
    iframe.set_src(url);
    with_written(registry_id, session_id, |w| *w = Some(IframeContent::Src(url.to_owned())));
}

pub(crate) fn load_html_mounted(registry_id: u64, session_id: u32, html: &str) {
    let Some(iframe) = cloned_iframe(registry_id, session_id) else {
        return;
    };
    iframe.set_srcdoc(html);
    with_written(registry_id, session_id, |w| *w = Some(IframeContent::Srcdoc(html.to_owned())));
}

pub(crate) fn reload_mounted(registry_id: u64, session_id: u32, desired_url: &str, srcdoc: Option<&str>) {
    let Some(iframe) = cloned_iframe(registry_id, session_id) else {
        return;
    };
    if let Some(html) = srcdoc {
        iframe.set_srcdoc(html);
        return;
    }
    if let Some(win) = iframe.content_window()
        && win.location().reload().is_ok()
    {
        return;
    }
    if !desired_url.is_empty() {
        // IDL setter forces reload even when the `src` attribute already equals `desired_url`.
        iframe.set_src(desired_url);
    }
}

pub(crate) fn post_message_mounted(
    registry_id: u64,
    session_id: u32,
    message: &str,
) -> Result<(), NvModStatus> {
    let Some(iframe) = cloned_iframe(registry_id, session_id) else {
        return Err(NvModStatus::NotFound);
    };
    let Some(win) = iframe.content_window() else {
        return Err(NvModStatus::NotFound);
    };
    win.post_message(&JsValue::from_str(message), "*")
        .map_err(|_| NvModStatus::InternalError)
}

pub(crate) fn detach_session_iframe(registry_id: u64, session_id: u32) {
    let (prev, removed_listener) = DOM_STATES.with(|states| {
        let mut map = states.borrow_mut();
        let Some(st) = map.get_mut(&registry_id) else {
            return (None, None);
        };
        let prev = st.iframes.remove(&session_id);
        let listener = if st.registry.session_count() == 0 {
            st.message_listener.take()
        } else {
            None
        };
        if st.iframes.is_empty() && st.message_listener.is_none() {
            map.remove(&registry_id);
        }
        (prev, listener)
    });
    if let Some(prev) = prev {
        prev.detach_listeners();
    }
    if let Some(cb) = removed_listener {
        detach_window_message_listener(cb);
    }
}

pub(crate) fn teardown_registry(registry_id: u64) {
    let removed = DOM_STATES.with(|states| states.borrow_mut().remove(&registry_id));
    if let Some(mut st) = removed {
        for (_, mounted) in st.iframes.drain() {
            mounted.detach_listeners();
        }
        if let Some(cb) = st.message_listener.take() {
            detach_window_message_listener(cb);
        }
    }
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
