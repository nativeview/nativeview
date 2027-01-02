//! Live `wasm32` DOM reconciliation, state-preserving moves, focus recovery, microtasks, and scroll sync.

pub(crate) mod anchor_fallback;
pub(crate) mod anchors;
pub(crate) mod box_shape;
pub(crate) mod concentric;
pub(crate) mod dom;
pub(crate) mod dom_move;
pub(crate) mod element;
pub(crate) mod focus_recovery;
pub(crate) mod held_scroll;
pub(crate) mod hooks;
pub(crate) mod inline;
pub(crate) mod kept_scroll;
pub(crate) mod layout_observer;
pub(crate) mod list_markers;
pub mod microtask;
pub(crate) mod scroll_dom;
pub(crate) mod theme_color;
pub(crate) mod transition_suppress;

/// Returns the active browser `Document`, if running in a window context.
pub fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// Live `.value` of an `<input>`, `<textarea>`, or `<select>` (`None` for any other element).
pub fn read_dom_control_value(el: &web_sys::Element) -> Option<String> {
    use wasm_bindgen::JsCast;
    el.dyn_ref::<web_sys::HtmlInputElement>().map(web_sys::HtmlInputElement::value)
        .or_else(|| el.dyn_ref::<web_sys::HtmlTextAreaElement>().map(web_sys::HtmlTextAreaElement::value))
        .or_else(|| el.dyn_ref::<web_sys::HtmlSelectElement>().map(web_sys::HtmlSelectElement::value))
}

/// Writes `.value` on a live `<input>`, `<textarea>`, or `<select>` only when it differs, so an
/// unchanged value never resets the caret or selection. Returns `true` when `.value` was written
/// (the browser then moved the caret/selection programmatically).
pub fn write_dom_control_value(el: &web_sys::Element, val: &str) -> bool {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        let differs = inp.value() != val;
        if differs { inp.set_value(val); }
        differs
    } else if let Some(ta) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        let differs = ta.value() != val;
        if differs { ta.set_value(val); }
        differs
    } else if let Some(sel) = el.dyn_ref::<web_sys::HtmlSelectElement>() && sel.value() != val {
        sel.set_value(val);
        true
    } else {
        false
    }
}

/// Syncs a live form control's `.value` and `.disabled` IDL state, writing each only when it differs.
pub fn sync_dom_control(el: &web_sys::Element, val: &str, disabled: bool) {
    write_dom_control_value(el, val);
    write_dom_control_disabled(el, disabled);
}

/// Writes `.disabled` on a live `<input>`, `<textarea>`, or `<select>` only when it differs.
pub fn write_dom_control_disabled(el: &web_sys::Element, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        if inp.disabled() != disabled { inp.set_disabled(disabled); }
    } else if let Some(ta) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        if ta.disabled() != disabled { ta.set_disabled(disabled); }
    } else if let Some(sel) = el.dyn_ref::<web_sys::HtmlSelectElement>()
        && sel.disabled() != disabled
    {
        sel.set_disabled(disabled);
    }
}

/// DOM attribute on `<html>` corresponding to `document.documentElement.dataset.nvTier`.
pub const DEVICE_TIER_ATTR: &str = "data-nv-tier";

/// Reads the live browser [`nativeview_abi::DeviceTier`] from `document.__nvHost?.deviceTier` or
/// `document.documentElement?.getAttribute("data-nv-tier")`, defaulting to `Standard`.
#[must_use]
pub fn browser_device_tier(document: &web_sys::Document) -> nativeview_abi::DeviceTier {
    let host_tier =
        js_sys::Reflect::get(document.as_ref(), &wasm_bindgen::JsValue::from_str("__nvHost"))
            .ok()
            .filter(|v| v.is_object())
            .and_then(|host| {
                js_sys::Reflect::get(&host, &wasm_bindgen::JsValue::from_str("deviceTier")).ok()
            })
            .and_then(|v| v.as_string());
    let dataset_tier = document
        .document_element()
        .and_then(|el| el.get_attribute(DEVICE_TIER_ATTR));
    host_tier
        .as_deref()
        .and_then(nativeview_abi::DeviceTier::parse)
        .or_else(|| dataset_tier.as_deref().and_then(nativeview_abi::DeviceTier::parse))
        .unwrap_or(nativeview_abi::DeviceTier::Standard)
}

/// Constructs a live browser [`nativeview_tables::media::MediaEnv`] from `window` (viewport
/// dimensions, color scheme, reduced motion, coarse pointer, contrast, forced colors, print, and
/// [`nativeview_abi::DeviceTier`]).
#[must_use]
pub fn browser_media_env(window: &web_sys::Window) -> nativeview_tables::media::MediaEnv {
    use nativeview_tables::media::{MediaContrastPref, MediaEnv};
    let width_pt = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(MediaEnv::default().width_pt, |v| v as f32);
    let height_pt = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(MediaEnv::default().height_pt, |v| v as f32);
    let matches = |q: &str| {
        window
            .match_media(q)
            .ok()
            .flatten()
            .is_some_and(|mql| mql.matches())
    };
    let device_tier = window
        .document()
        .map_or(nativeview_abi::DeviceTier::Standard, |doc| {
            browser_device_tier(&doc)
        });
    let contrast = if matches("(prefers-contrast: more)") {
        MediaContrastPref::More
    } else if matches("(prefers-contrast: less)") {
        MediaContrastPref::Less
    } else if matches("(prefers-contrast: custom)") {
        MediaContrastPref::Custom
    } else {
        MediaContrastPref::NoPreference
    };
    MediaEnv {
        width_pt,
        height_pt,
        dark_mode: matches("(prefers-color-scheme: dark)"),
        reduced_motion: matches("(prefers-reduced-motion: reduce)"),
        coarse_pointer: matches("(pointer: coarse)"),
        device_tier,
        is_print: matches("print"),
        contrast,
        forced_colors: matches("(forced-colors: active)"),
        ..MediaEnv::default()
    }
}

impl crate::WebBackend {
    /// Probes live browser media queries from `window`, clamps dimensions to the surface's active
    /// viewport when finite and positive, and stores the result when it differs. Returns `true`
    /// when `media_env` changed.
    pub fn sync_browser_media_env(&mut self, window: &web_sys::Window) -> bool {
        let mut env = browser_media_env(window);
        if self.viewport.width.is_finite() && self.viewport.width > 0.0 {
            env.width_pt = self.viewport.width;
        }
        if self.viewport.height.is_finite() && self.viewport.height > 0.0 {
            env.height_pt = self.viewport.height;
        }
        if env != self.media_env {
            self.media_env = env;
            if nativeview_tables::usage::list_style_used()
                && let Some(root) = self.mount_root.as_ref()
            {
                crate::wasm::list_markers::sync(root);
            }
            true
        } else {
            false
        }
    }
}
