//! Browser [`HistoryBackend`] backed by `web_sys::Window`, `History` and `Location`.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::throttle::{Offer, WriteThrottle};
use super::{EntryState, HistoryBackend, WebHistoryError, HISTORY_STATE_KEY};

/// A `history.go` whose `popstate` did not arrive after this long went nowhere.
const GO_TIMEOUT_MS: f64 = 1000.0;

struct Write {
    push: bool,
    url: String,
    state: EntryState,
}

struct Inner {
    window: web_sys::Window,
    history: web_sys::History,
    location: web_sys::Location,
    throttle: WriteThrottle<Write>,
    /// Start of a `history.go` that has not arrived.
    going_since: Option<f64>,
    /// Writes for the entry a `history.go` leads to.
    held: Vec<Write>,
}

impl Inner {
    fn is_going(&self) -> bool {
        self.going_since.is_some_and(|at| (js_sys::Date::now() - at).abs() < GO_TIMEOUT_MS)
    }

    /// The write the entry will have, if it is not made yet.
    fn pending(&self) -> Option<&Write> {
        self.held.last().or_else(|| self.throttle.waiting())
    }

    fn write(&self, write: &Write) -> bool {
        // Other properties of a changed entry belong to someone else; a new entry starts empty.
        let object = js_sys::Object::new();
        if !write.push
            && let Ok(existing) = self.history.state()
            && existing.is_object()
        {
            let _ = js_sys::Object::assign(&object, existing.unchecked_ref());
        }
        let _ = js_sys::Reflect::set(
            &object,
            &JsValue::from_str(HISTORY_STATE_KEY),
            &JsValue::from_str(&write.state.encode()),
        );
        if write.push {
            self.history.push_state_with_url(&object, "", Some(&write.url))
        } else {
            self.history.replace_state_with_url(&object, "", Some(&write.url))
        }
        .is_ok()
    }

    /// Makes the write that waits for the rate limit, before its entry is left.
    fn flush(&mut self) {
        if let Some(write) = self.throttle.take(js_sys::Date::now()) {
            self.write(&write);
        }
    }

    fn arrive(&mut self) {
        self.going_since = None;
        // The entry it was meant for is no longer the current one.
        self.throttle.discard();
        for write in std::mem::take(&mut self.held) {
            self.write(&write);
        }
    }

    fn settle(&mut self) {
        if self.going_since.is_some() && !self.is_going() {
            self.arrive();
        }
    }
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
/// browsers allow are combined; everything written while a `go` is under way waits for its arrival.
pub struct BrowserHistoryBackend {
    inner: Rc<RefCell<Inner>>,
    wake: Closure<dyn FnMut()>,
    popstate: Option<Listener>,
    _pagehide: Option<Listener>,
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
        let inner = Rc::new(RefCell::new(Inner {
            window: window.clone(),
            history,
            location,
            throttle: WriteThrottle::new(js_sys::Date::now()),
            going_since: None,
            held: Vec::new(),
        }));
        let woken = Rc::downgrade(&inner);
        let wake = Closure::<dyn FnMut()>::new(move || {
            if let Some(inner) = woken.upgrade() {
                let mut inner = inner.borrow_mut();
                if let Some(write) = inner.throttle.woke(js_sys::Date::now()) {
                    inner.write(&write);
                }
            }
        });
        let hidden = Rc::downgrade(&inner);
        let pagehide = Listener::new(&window, "pagehide", move |_| {
            if let Some(inner) = hidden.upgrade() {
                inner.borrow_mut().flush();
            }
        });
        Ok(Self { inner, wake, popstate: None, _pagehide: pagehide })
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
            if let Some(inner) = inner.upgrade() {
                inner.borrow_mut().arrive();
            }
            callback();
        });
        if self.popstate.is_some() {
            Ok(())
        } else {
            Err(WebHistoryError::PopStateRegistrationFailed)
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

impl HistoryBackend for BrowserHistoryBackend {
    fn current_href(&self) -> String {
        let inner = self.inner.borrow();
        if let Some(write) = inner.pending() {
            return write.url.clone();
        }
        let path = inner.location.pathname().unwrap_or_else(|_| "/".to_owned());
        let search = inner.location.search().unwrap_or_default();
        let hash = inner.location.hash().unwrap_or_default();
        format!("{path}{search}{hash}")
    }

    fn current_state(&self) -> Option<EntryState> {
        let inner = self.inner.borrow();
        if let Some(write) = inner.pending() {
            return Some(write.state.clone());
        }
        let state = inner.history.state().ok().filter(JsValue::is_object)?;
        let raw = js_sys::Reflect::get(&state, &JsValue::from_str(HISTORY_STATE_KEY)).ok()?;
        EntryState::decode(&raw.as_string()?)
    }

    fn push(&mut self, url: &str, state: &EntryState) -> bool {
        let mut inner = self.inner.borrow_mut();
        inner.settle();
        let write = Write { push: true, url: url.to_owned(), state: state.clone() };
        if inner.is_going() {
            inner.held.push(write);
            return true;
        }
        inner.flush();
        inner.throttle.wrote(js_sys::Date::now());
        inner.write(&write)
    }

    fn replace(&mut self, url: &str, state: &EntryState) {
        let mut inner = self.inner.borrow_mut();
        inner.settle();
        let write = Write { push: false, url: url.to_owned(), state: state.clone() };
        if inner.is_going() {
            inner.held.push(write);
            return;
        }
        match inner.throttle.offer(js_sys::Date::now(), write) {
            Offer::Write(write) => {
                inner.write(&write);
            }
            Offer::WakeIn(ms) => {
                let _ = inner.window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    self.wake.as_ref().unchecked_ref(),
                    ms.ceil() as i32,
                );
            }
            Offer::Wait => {}
        }
    }

    fn go(&mut self, delta: isize) {
        let mut inner = self.inner.borrow_mut();
        inner.settle();
        inner.flush();
        if inner.history.go_with_delta(delta as i32).is_ok() {
            inner.going_since = Some(js_sys::Date::now());
        }
    }

    fn is_going(&self) -> bool {
        self.inner.borrow().is_going()
    }

    fn first_entry_id(&self) -> u64 {
        js_sys::Date::now() as u64 * 1000
    }

    fn scroll_to_anchor(&mut self, id: &str) -> bool {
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
        self.inner.borrow().window.scroll_to_with_x_and_y(0.0, 0.0);
    }

    fn origin(&self) -> Option<String> {
        self.inner.borrow().location.origin().ok().filter(|o| !o.is_empty() && o != "null")
    }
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
