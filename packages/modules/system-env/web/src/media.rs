//! Reactive native MediaQueryList wrapper.

use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::MediaQueryList;

/// A live browser media query. No listeners are installed until subscribed.
pub struct MediaProbe(MediaQueryList);

/// Evaluates arbitrary CSS query syntax using the browser's own parser.
pub fn match_media(query: &str) -> Result<MediaProbe, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("No browser window"))?;
    window
        .match_media(query)?
        .map(MediaProbe)
        .ok_or_else(|| JsValue::from_str("matchMedia unavailable"))
}

impl MediaProbe {
    /// The current browser match.
    pub fn matches(&self) -> bool {
        self.0.matches()
    }

    /// Reports the current match immediately and again on each change.
    pub fn subscribe(
        &self,
        callback: impl Fn(bool) + 'static,
    ) -> Result<MediaSubscription, JsValue> {
        let list = self.0.clone();
        let callback = std::rc::Rc::new(callback);
        let change = callback.clone();
        let listener = Closure::<dyn Fn()>::new(move || change(list.matches()));
        self.0
            .add_event_listener_with_callback("change", listener.as_ref().unchecked_ref())?;
        let guard = MediaSubscription {
            list: self.0.clone(),
            listener,
        };
        callback(self.matches());
        Ok(guard)
    }
}

/// Dropping this value unregisters precisely this listener.
#[must_use]
pub struct MediaSubscription {
    list: MediaQueryList,
    listener: Closure<dyn Fn()>,
}

impl Drop for MediaSubscription {
    fn drop(&mut self) {
        let _ = self
            .list
            .remove_event_listener_with_callback("change", self.listener.as_ref().unchecked_ref());
    }
}
