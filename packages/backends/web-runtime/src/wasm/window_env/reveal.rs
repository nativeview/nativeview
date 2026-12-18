//! Keeps the focused text field above the soft keyboard. Browsers scroll a focused field into
//! view only when the keyboard shrinks a viewport; with an overlaying keyboard (VirtualKeyboard
//! `overlaysContent`, an undone iOS Safari pan) nothing moves, and with `KeyboardAvoidingView`
//! padding the field's scroll container shrinks after focus already scrolled. Each scrollable
//! ancestor, innermost first, scrolls by [`reveal_delta`] into its own scrollport clipped at
//! [`keyboard_reveal_limit`], the same one-axis step the layout scene uses for focus traversal.

use nativeview_abi::keyboard::KeyboardInsets;
use nativeview_abi::reveal::reveal_delta;
use wasm_bindgen::JsCast;

use super::keyboard::keyboard_reveal_limit;
use super::live::accepts_text;

/// Ancestors visited at most (bounds pathological DOM depth).
const MAX_ANCESTORS: usize = 256;

/// Scrolls the scrollable ancestors of `document.activeElement` (a text field) so it ends above
/// `keyboard` in a layout viewport `layout_height` tall. No-op without a visible keyboard.
pub(super) fn reveal_focused_field(window: &web_sys::Window, layout_height: f32, keyboard: KeyboardInsets) {
    let Some(limit) = keyboard_reveal_limit(layout_height, keyboard) else { return };
    let Some(target) = window.document().and_then(|d| d.active_element()) else { return };
    if !accepts_text(&target) {
        return;
    }
    let mut node = target.parent_element();
    for _ in 0..MAX_ANCESTORS {
        let Some(el) = node else { break };
        if let Some(scroller) = el.dyn_ref::<web_sys::HtmlElement>().filter(|h| scrolls_vertically(window, h)) {
            let field = target.get_bounding_client_rect();
            let port = scroller.get_bounding_client_rect();
            let port_top = port.top() as f32 + scroller.client_top() as f32;
            let port_bottom = (port_top + scroller.client_height() as f32).min(limit);
            if port_bottom > port_top {
                let delta = reveal_delta(field.top() as f32, field.bottom() as f32, port_top, port_bottom);
                if delta.abs() >= 0.5 {
                    scroller.scroll_by_with_x_and_y(0.0, f64::from(delta));
                }
            }
        }
        node = el.parent_element();
    }
}

/// Whether `el` is a vertical scroll container with content to scroll.
fn scrolls_vertically(window: &web_sys::Window, el: &web_sys::HtmlElement) -> bool {
    if el.scroll_height() <= el.client_height() {
        return false;
    }
    window
        .get_computed_style(el)
        .ok()
        .flatten()
        .and_then(|style| style.get_property_value("overflow-y").ok())
        .is_some_and(|o| matches!(o.as_str(), "auto" | "scroll" | "overlay"))
}
