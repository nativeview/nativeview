//! State-preserving DOM moves (`wasm32`). `ParentNode.moveBefore()` keeps a connected subtree's
//! imperative state (top layer `<dialog>` / `[popover]`, focus, `<iframe>` documents) across a
//! reorder or retag; the `insertBefore()` / `appendChild()` fallback runs the removing steps, so
//! the caller re-syncs every plugin node of the moved subtree.

use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(inline_js = "
function nvMove(canMove, parent, child, before) {
  if (canMove && parent.isConnected && child.isConnected) {
    try { parent.moveBefore(child, before); return true; } catch (_) {}
  }
  return false;
}
export function nv_place_child(canMove, parent, child, before) {
  if (nvMove(canMove, parent, child, before)) return true;
  try { parent.insertBefore(child, before); } catch (_) {}
  return false;
}
export function nv_retag_element(canMove, oldEl, freshEl) {
  const parent = oldEl.parentNode;
  let preserved = false;
  if (parent && oldEl.isConnected) {
    parent.insertBefore(freshEl, oldEl);
    preserved = true;
    while (preserved && oldEl.firstChild) preserved = nvMove(canMove, freshEl, oldEl.firstChild, null);
  }
  while (oldEl.firstChild) freshEl.appendChild(oldEl.firstChild);
  if (freshEl.parentNode) oldEl.remove(); else oldEl.replaceWith(freshEl);
  return preserved;
}
")]
extern "C" {
    #[wasm_bindgen(js_name = nv_place_child)]
    fn place_child_with(
        can_move: bool,
        parent: &web_sys::Element,
        child: &web_sys::Element,
        before: Option<&web_sys::Node>,
    ) -> bool;

    #[wasm_bindgen(js_name = nv_retag_element)]
    fn retag_element_with(can_move: bool, old: &web_sys::Element, fresh: &web_sys::Element) -> bool;
}

/// Whether the browser moves an element without forgetting its state.
#[inline]
pub(crate) fn can_move() -> bool {
    crate::web_caps().has(crate::WebCap::MoveBefore)
}

/// Places `child` before `before` (append when `None`) inside `parent`; `true` when a connected
/// `child` moved with `moveBefore()` (state preserved).
pub(crate) fn place_child(parent: &web_sys::Element, child: &web_sys::Element, before: Option<&web_sys::Node>) -> bool {
    place_child_with(can_move(), parent, child, before)
}

/// Replaces `old` with `fresh` (a retag), moving `old`'s children into `fresh`; `true` when every
/// child moved with `moveBefore()` (descendant state preserved).
pub(crate) fn retag_element(old: &web_sys::Element, fresh: &web_sys::Element) -> bool {
    retag_element_with(can_move(), old, fresh)
}

/// Returns `true` when `el` is an `OverlayLayer::Toast` viewport currently portaled inside a live
/// `:modal` `<dialog>` (stamped with [`crate::document_host::PORTALED_TOAST_ATTR`]).
pub(crate) fn is_portaled_toast_in_modal(el: &web_sys::Element) -> bool {
    crate::document_host::is_portaled_toast(el)
        && el
            .parent_element()
            .is_some_and(|p| p.is_connected() && p.matches(":modal").unwrap_or(false))
}
