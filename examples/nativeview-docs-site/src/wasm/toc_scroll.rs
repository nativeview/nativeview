//! Minimal browser DOM glue for `nativeview-docs` scroll-spy and `#hash` URL synchronization.
//!
//! All heading-selection logic, programmatic ToC jump math, echo suppression, and bottom-of-page
//! clamping live in `nativeview_docs` (`DocsScrollSpyState`), while `history.scrollRestoration =
//! "manual"` and `entry_id` stamping in `history.state` are owned by
//! `nativeview_router::BrowserHistoryBackend`. This module only measures browser CSS Flexbox
//! heading geometry for `DocsStateHandle::set_scroll_spy_layout` and synchronizes `location.hash`.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::JsValue;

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
