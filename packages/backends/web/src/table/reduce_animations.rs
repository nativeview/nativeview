//! The reader's `prefers-reduced-motion` setting, for every plugin that animates in the browser.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

fn query() -> Option<web_sys::MediaQueryList> {
    web_sys::window()?.match_media("(prefers-reduced-motion: reduce)").ok().flatten()
}

/// Whether the reader asked the system for reduced motion right now.
#[must_use]
pub fn prefers_reduce_animations() -> bool {
    query().is_some_and(|query| query.matches())
}

/// Calls a function whenever the reader turns the setting on or off, until it is dropped.
#[derive(Debug)]
pub struct ReduceAnimationsWatch {
    query: web_sys::MediaQueryList,
    listener: Closure<dyn FnMut()>,
}

impl ReduceAnimationsWatch {
    /// `None` in a browser without media queries.
    #[must_use]
    pub fn new(changed: impl FnMut() + 'static) -> Option<Self> {
        let (query, listener) = (query()?, Closure::<dyn FnMut()>::new(changed));
        query.add_event_listener_with_callback("change", listener.as_ref().unchecked_ref()).ok()?;
        Some(Self { query, listener })
    }
}

impl Drop for ReduceAnimationsWatch {
    fn drop(&mut self) {
        let _ = self.query.remove_event_listener_with_callback("change", self.listener.as_ref().unchecked_ref());
    }
}
