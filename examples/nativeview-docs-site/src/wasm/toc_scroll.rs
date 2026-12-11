//! Minimal browser DOM glue for `nativeview-docs` scroll-spy, `#hash` URL synchronization, and
//! per-history-entry scroll restoration.
//!
//! All heading-selection logic, programmatic ToC jump math, echo suppression, bottom-of-page
//! clamping, and the Back / Forward scroll memory live in `nativeview_docs` (`DocsScrollSpyState`,
//! `ScrollHistory`, shared with desktop `skia-shell`). This module only measures browser CSS
//! Flexbox heading geometry for `DocsStateHandle::set_scroll_spy_layout`, synchronizes
//! `location.hash`, and stores each entry's `ScrollHistory` key in `history.state`.

use nativeview_docs::{DocsStateHandle, ScrollHistory};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::JsValue;

/// Property of `history.state` holding the entry's `ScrollHistory` key, namespaced so other
/// scripts' state never collides with it.
const SCROLL_KEY_PROP: &str = "__nvScrollKey";

fn browser_history() -> Option<web_sys::History> {
    web_sys::window()?.history().ok()
}

/// `ScrollHistory` key stored in the active entry's `history.state` (`None` for entries the docs
/// never stamped, e.g. native `#fragment` navigations, or state written by other scripts).
pub(super) fn history_entry_key() -> Option<u64> {
    let state = browser_history()?.state().ok()?;
    if !state.is_object() {
        return None;
    }
    let key = js_sys::Reflect::get(&state, &JsValue::from_str(SCROLL_KEY_PROP)).ok()?;
    ScrollHistory::key_from_js_number(key.as_f64()?)
}

/// Stores `key` in the active entry's `history.state` (URL unchanged), keeping any other
/// properties an object state already carries.
pub(super) fn stamp_history_entry(key: u64) {
    let Some(history) = browser_history() else { return };
    let next = js_sys::Object::new();
    if let Ok(state) = history.state()
        && state.is_object()
    {
        js_sys::Object::assign(&next, state.unchecked_ref());
    }
    #[allow(clippy::cast_precision_loss)] // keys stay <= `ScrollHistory::MAX_KEY` (2^53 - 1)
    let value = JsValue::from_f64(key.min(ScrollHistory::MAX_KEY) as f64);
    if js_sys::Reflect::set(&next, &JsValue::from_str(SCROLL_KEY_PROP), &value).is_ok() {
        let _ = history.replace_state(&next, "");
    }
}

/// Takes scroll restoration over from the browser and adopts the active entry: a reload keeps
/// its stamped key, a fresh entry gets one seeded from the clock (keys must stay unique across
/// reloads, and stay exact as JS numbers: `ms * 1024 < 2^53`).
pub(super) fn adopt_browser_history(state: &DocsStateHandle) {
    let Some(history) = browser_history() else {
        return;
    };
    let _ = history.set_scroll_restoration(web_sys::ScrollRestoration::Manual);
    let seed = (js_sys::Date::now() as u64).saturating_mul(1024);
    if let Some(key) = state.write_with(|s| s.adopt_history_entry(history_entry_key(), seed)) {
        stamp_history_entry(key);
    }
}

/// Measures `docs-main-scroll`'s client height and each ToC heading's content-space Y offset from
/// live DOM geometry (scroll-offset-independent so `on_scroll` evaluates against it in Rust).
pub(super) fn measure_dom_scroll_spy_metrics() -> Option<(f32, Vec<(String, f32)>)> {
    let doc = web_sys::window()?.document()?;
    let main = doc
        .query_selector("[data-testid=\"docs-main-scroll\"]")
        .ok()??;
    let nodes = main.query_selector_all("[data-docs-heading-id]").ok()?;
    let count = nodes.length();
    let main_top = main.get_bounding_client_rect().top();
    let scroll_top = f64::from(main.scroll_top());
    let mut headings = Vec::with_capacity(count as usize);
    for idx in 0..count {
        if let Some(node) = nodes.item(idx)
            && let Ok(el) = node.dyn_into::<web_sys::Element>()
            && let Some(id) = el.get_attribute("data-docs-heading-id")
            && !id.is_empty()
        {
            let content_y = (el.get_bounding_client_rect().top() - main_top + scroll_top).max(0.0);
            headings.push((id, content_y as f32));
        }
    }
    Some((main.client_height() as f32, headings))
}

/// Synchronizes `location.hash` to `#<anchor>` via `history.replaceState` without creating a new
/// browser history entry or reloading the page.
pub(super) fn sync_url_hash(anchor: &str) {
    if anchor.is_empty() {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let desired = format!("#{anchor}");
    let current = window.location().hash().unwrap_or_default();
    if current != desired
        && let Ok(history) = window.history()
    {
        // Keep the entry's scroll-history key.
        let state = history.state().unwrap_or(JsValue::NULL);
        let _ = history.replace_state_with_url(&state, "", Some(&desired));
    }
}

/// Reads the initial `#hash` fragment (without leading `#`), if present.
pub(super) fn initial_url_hash() -> Option<String> {
    let raw = web_sys::window()?.location().hash().ok()?;
    let trimmed = raw.strip_prefix('#').unwrap_or(&raw).trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}
