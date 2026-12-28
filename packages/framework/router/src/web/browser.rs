//! Browser [`HistoryBackend`] backed by `web_sys::Window`, `History` and `Location`.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::outbox::{Act, Outbox};
use super::{EntryState, HistoryBackend, WebHistoryError, HISTORY_STATE_KEY};

#[derive(Debug, Clone)]
struct Write {
    url: String,
    state: EntryState,
}

struct Inner {
    window: web_sys::Window,
    history: web_sys::History,
    location: web_sys::Location,
    wake: js_sys::Function,
    outbox: Outbox<Write>,
}

/// Runs `$call` of the outbox and does in the browser what it says. The value tells whether the
/// browser accepted every change.
macro_rules! through_outbox {
    ($inner:expr, $method:ident $(, $arg:expr)*) => {{
        let Inner { window, history, wake, outbox, .. } = &mut *$inner;
        let mut accepted = true;
        outbox.$method(js_sys::Date::now() $(, $arg)*, &mut |act| accepted &= perform(window, history, wake, act));
        accepted
    }};
}

fn perform(window: &web_sys::Window, history: &web_sys::History, wake: &js_sys::Function, act: Act<Write>) -> bool {
    match act {
        Act::Push(write) => history.push_state_with_url(&state_object(None, &write), "", Some(&write.url)).is_ok(),
        Act::Replace(write) => {
            // Other properties of the entry belong to someone else.
            let object = state_object(history.state().ok(), &write);
            history.replace_state_with_url(&object, "", Some(&write.url)).is_ok()
        }
        Act::Go(delta) => history.go_with_delta(delta as i32).is_ok(),
        Act::WakeIn(ms) => {
            window.set_timeout_with_callback_and_timeout_and_arguments_0(wake, ms.ceil() as i32).is_ok()
        }
    }
}

fn state_object(existing: Option<JsValue>, write: &Write) -> js_sys::Object {
    let object = js_sys::Object::new();
    if let Some(existing) = existing.filter(JsValue::is_object) {
        let _ = js_sys::Object::assign(&object, existing.unchecked_ref());
    }
    let state = JsValue::from_str(&write.state.encode());
    let _ = js_sys::Reflect::set(&object, &JsValue::from_str(HISTORY_STATE_KEY), &state);
    object
}

/// `target.addEventListener` for as long as this lives.
struct Listener {
    target: web_sys::EventTarget,
    event: &'static str,
    callback: Closure<dyn FnMut(web_sys::Event)>,
}

impl Listener {
    fn new(
        target: &web_sys::EventTarget,
        event: &'static str,
        callback: impl FnMut(web_sys::Event) + 'static,
    ) -> Option<Self> {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(callback);
        target
            .add_event_listener_with_callback(event, callback.as_ref().unchecked_ref())
            .ok()?;
        Some(Self { target: target.clone(), event, callback })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self
            .target
            .remove_event_listener_with_callback(self.event, self.callback.as_ref().unchecked_ref());
    }
}

/// Browser [`HistoryBackend`]. Changes of the current entry that follow each other faster than
/// browsers allow are combined; everything asked for while a `go` is under way waits for its arrival.
pub struct BrowserHistoryBackend {
    inner: Rc<RefCell<Inner>>,
    _wake: Closure<dyn FnMut()>,
    popstate: Option<Listener>,
    restore: Option<(i32, Closure<dyn FnMut()>)>,
}

impl BrowserHistoryBackend {
    /// Creates a backend attached to the global `window`.
    pub fn new() -> Result<Self, WebHistoryError> {
        Self::from_window(web_sys::window().ok_or(WebHistoryError::NoWindow)?)
    }

    /// Creates a backend attached to an explicit `web_sys::Window`, setting
    /// `history.scrollRestoration = "manual"`: the router restores scroll offsets itself.
    pub fn from_window(window: web_sys::Window) -> Result<Self, WebHistoryError> {
        let history = window.history().map_err(|_| WebHistoryError::HistoryUnavailable)?;
        let _ = history.set_scroll_restoration(web_sys::ScrollRestoration::Manual);
        let location = window.location();
        let mut wake = None;
        let inner = Rc::new_cyclic(|this: &Weak<RefCell<Inner>>| {
            let this = this.clone();
            let woken = Closure::<dyn FnMut()>::new(move || {
                if let Some(inner) = this.upgrade() {
                    through_outbox!(inner.borrow_mut(), woke);
                }
            });
            let function = woken.as_ref().unchecked_ref::<js_sys::Function>().clone();
            wake = Some(woken);
            let outbox = Outbox::new(js_sys::Date::now());
            RefCell::new(Inner { window: window.clone(), history, location, wake: function, outbox })
        });
        let _wake = wake.ok_or(WebHistoryError::HistoryUnavailable)?;
        Ok(Self { inner, _wake, popstate: None, restore: None })
    }

    /// Registers a `window` `"popstate"` listener, detaching any previous listener first.
    pub fn register_popstate<F>(&mut self, mut callback: F) -> Result<(), WebHistoryError>
    where
        F: FnMut() + 'static,
    {
        self.unregister_popstate();
        let window = self.inner.borrow().window.clone();
        let inner = Rc::downgrade(&self.inner);
        self.popstate = Listener::new(&window, "popstate", move |_| {
            let on_the_way = inner.upgrade().is_some_and(|inner| {
                let mut inner = inner.borrow_mut();
                through_outbox!(inner, arrived);
                inner.outbox.is_going(js_sys::Date::now())
            });
            if !on_the_way {
                callback();
            }
        });
        if self.popstate.is_some() {
            Ok(())
        } else {
            Err(WebHistoryError::PopStateRegistrationFailed)
        }
    }

    fn cancel_restore(&mut self) {
        if let Some((handle, _)) = self.restore.take() {
            let _ = self.inner.borrow().window.cancel_animation_frame(handle);
        }
    }

    /// Detaches the active `"popstate"` listener, if any.
    pub fn unregister_popstate(&mut self) {
        self.popstate = None;
    }

    /// Returns `true` if a `"popstate"` listener is currently registered.
    #[inline]
    pub fn has_popstate_listener(&self) -> bool {
        self.popstate.is_some()
    }
}

impl Drop for BrowserHistoryBackend {
    fn drop(&mut self) { self.cancel_restore(); }
}

impl HistoryBackend for BrowserHistoryBackend {
    fn listen(&mut self, wake: Box<dyn FnMut()>) -> Result<(), WebHistoryError> {
        self.register_popstate(wake)
    }

    fn unlisten(&mut self) {
        self.unregister_popstate();
        self.cancel_restore();
    }

    fn window_offset(&self) -> Option<(f64, f64)> {
        let inner = self.inner.borrow();
        Some((inner.window.scroll_x().ok()?, inner.window.scroll_y().ok()?))
    }

    fn restore_window(&mut self, x: f64, y: f64) {
        self.cancel_restore();
        let window = self.inner.borrow().window.clone();
        let target = window.clone();
        let callback = Closure::<dyn FnMut()>::new(move || target.scroll_to_with_x_and_y(x, y));
        if let Ok(handle) = window.request_animation_frame(callback.as_ref().unchecked_ref()) {
            self.restore = Some((handle, callback));
        } else {
            window.scroll_to_with_x_and_y(x, y);
        }
    }

    fn current_href(&self) -> String {
        let inner = self.inner.borrow();
        if let Some(write) = inner.outbox.pending() {
            return write.url.clone();
        }
        let path = inner.location.pathname().unwrap_or_else(|_| "/".to_owned());
        let search = inner.location.search().unwrap_or_default();
        let hash = inner.location.hash().unwrap_or_default();
        format!("{path}{search}{hash}")
    }

    fn current_state(&self) -> Option<EntryState> {
        let inner = self.inner.borrow();
        if let Some(write) = inner.outbox.pending() {
            return Some(write.state.clone());
        }
        let state = inner.history.state().ok().filter(JsValue::is_object)?;
        let raw = js_sys::Reflect::get(&state, &JsValue::from_str(HISTORY_STATE_KEY)).ok()?;
        EntryState::decode(&raw.as_string()?)
    }

    fn push(&mut self, url: &str, state: &EntryState) -> bool {
        let write = Write { url: url.to_owned(), state: state.clone() };
        through_outbox!(self.inner.borrow_mut(), ask, Act::Push(write))
    }

    fn replace(&mut self, url: &str, state: &EntryState) {
        let write = Write { url: url.to_owned(), state: state.clone() };
        through_outbox!(self.inner.borrow_mut(), ask, Act::Replace(write));
    }

    fn go(&mut self, delta: isize) {
        through_outbox!(self.inner.borrow_mut(), ask, Act::Go(delta));
    }

    fn is_going(&self) -> bool {
        self.inner.borrow().outbox.is_going(js_sys::Date::now())
    }

    fn first_entry_id(&self) -> u64 {
        js_sys::Date::now() as u64 * 1000
    }

    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        self.cancel_restore();
        let id = id.strip_prefix('#').unwrap_or(id);
        let Some(el) = (!id.is_empty())
            .then(|| self.inner.borrow().window.document().and_then(|d| d.get_element_by_id(id)))
            .flatten()
        else {
            return false;
        };
        el.scroll_into_view();
        true
    }

    fn scroll_to_top(&mut self) {
        self.cancel_restore();
        self.inner.borrow().window.scroll_to_with_x_and_y(0.0, 0.0);
    }

    fn origin(&self) -> Option<String> {
        self.inner.borrow().location.origin().ok().filter(|o| !o.is_empty() && o != "null")
    }

    fn current_title(&self) -> Option<std::borrow::Cow<'_, str>> {
        Some(std::borrow::Cow::Owned(
            self.inner.borrow().window.document()?.title(),
        ))
    }

    fn set_title(&mut self, title: &str) {
        if let Some(doc) = self.inner.borrow().window.document() {
            doc.set_title(title);
        }
    }

    fn sync_meta(&mut self, meta: &[crate::route::RouteMeta]) {
        let Some(doc) = self.inner.borrow().window.document() else {
            return;
        };
        let Ok(Some(head)) = doc.query_selector("head") else {
            return;
        };
        let mut existing: Vec<web_sys::Element> = Vec::new();
        let mut cursor = head.first_element_child();
        while let Some(el) = cursor {
            cursor = el.next_element_sibling();
            if el.has_attribute(super::ROUTE_META_ATTR) {
                existing.push(el);
            }
        }
        let valid: Vec<&crate::route::RouteMeta> = meta.iter().filter(|m| m.is_valid()).collect();
        if existing.len() == valid.len()
            && existing.iter().zip(&valid).all(|(el, tag)| element_matches_meta(el, tag))
        {
            return;
        }
        for el in existing {
            el.remove();
        }
        for tag in valid {
            if let Some(el) = create_meta_element(&doc, tag) {
                let _ = head.append_child(&el);
            }
        }
    }

    fn navigate_external(&mut self, url: &str) -> bool {
        let Some(clean) = super::url::sanitize_external_url(url, None) else {
            return false;
        };
        self.inner.borrow().location.assign(&clean).is_ok()
    }
}

fn element_matches_meta(el: &web_sys::Element, tag: &crate::route::RouteMeta) -> bool {
    match tag {
        crate::route::RouteMeta::Name { name, content } => {
            el.tag_name().eq_ignore_ascii_case("meta")
                && el.get_attribute("name").as_deref() == Some(name.trim())
                && el.get_attribute("content").as_deref() == Some(content.as_ref())
                && !el.has_attribute("property")
        }
        crate::route::RouteMeta::Property { property, content } => {
            el.tag_name().eq_ignore_ascii_case("meta")
                && el.get_attribute("property").as_deref() == Some(property.trim())
                && el.get_attribute("content").as_deref() == Some(content.as_ref())
                && !el.has_attribute("name")
        }
        crate::route::RouteMeta::Canonical { href } => {
            el.tag_name().eq_ignore_ascii_case("link")
                && el.get_attribute("rel").as_deref() == Some("canonical")
                && el.get_attribute("href").as_deref() == Some(href.as_ref())
        }
    }
}

fn create_meta_element(
    doc: &web_sys::Document,
    tag: &crate::route::RouteMeta,
) -> Option<web_sys::Element> {
    let el = match tag {
        crate::route::RouteMeta::Name { name, content } => {
            let el = doc.create_element("meta").ok()?;
            el.set_attribute("name", name.trim()).ok()?;
            el.set_attribute("content", content).ok()?;
            el
        }
        crate::route::RouteMeta::Property { property, content } => {
            let el = doc.create_element("meta").ok()?;
            el.set_attribute("property", property.trim()).ok()?;
            el.set_attribute("content", content).ok()?;
            el
        }
        crate::route::RouteMeta::Canonical { href } => {
            let el = doc.create_element("link").ok()?;
            el.set_attribute("rel", "canonical").ok()?;
            el.set_attribute("href", href).ok()?;
            el
        }
    };
    el.set_attribute(super::ROUTE_META_ATTR, "").ok()?;
    Some(el)
}

/// Calls `callback` when the page is left, reloaded or closed, for as long as the result lives.
pub(crate) fn on_page_hide(mut callback: impl FnMut() + 'static) -> PageHide {
    PageHide {
        _listener: web_sys::window()
            .and_then(|window| Listener::new(&window, "pagehide", move |_| callback())),
    }
}

pub(crate) struct PageHide {
    _listener: Option<Listener>,
}

/// Asks before the window closes or reloads, for as long as this lives. The browser words the
/// question itself.
pub(crate) struct CloseQuestion {
    _listener: Option<Listener>,
}

impl CloseQuestion {
    pub(crate) fn new() -> Self {
        let listener = web_sys::window()
            .and_then(|window| Listener::new(&window, "beforeunload", |ev| ev.prevent_default()));
        Self { _listener: listener }
    }
}
