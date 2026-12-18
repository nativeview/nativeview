//! Live `wasm32` DOM reconciliation, state-preserving moves, focus recovery, microtasks, and scroll sync.

pub(crate) mod anchor_fallback;
pub(crate) mod anchors;
pub(crate) mod box_shape;
pub(crate) mod dom;
pub(crate) mod dom_move;
pub(crate) mod element;
pub(crate) mod focus_recovery;
pub(crate) mod inline;
pub(crate) mod layout_observer;
pub mod microtask;
pub(crate) mod scroll_dom;
pub(crate) mod theme_color;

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
