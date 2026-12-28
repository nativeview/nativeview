//! Surface-scoped DOM portaling helper keeping open `OverlayLayer::Toast` viewports interactive
//! when a native modal `<dialog>.showModal()` is open in the same `[data-nv-root]` surface.

use nativeview_backend_web::document_host::{
    PORTALED_TOAST_ATTR, is_portaled_toast, mark_portaled_toast, unmark_portaled_toast,
};
use wasm_bindgen::JsCast;

/// Saved original DOM location of a portaled toast element so it can be restored cleanly.
#[derive(Clone)]
pub(crate) struct SavedDomAnchor {
    parent: web_sys::Node,
    next_sibling: Option<web_sys::Node>,
}

/// Returns `true` when `a` and `b` belong to the same `[data-nv-root]` surface (or both sit
/// outside any NV mount root), preventing cross-surface modal toast portaling.
pub(crate) fn same_mount_root(a: &web_sys::Element, b: &web_sys::Element) -> bool {
    let sel = nativeview_backend_web::document_host::MOUNT_ROOT_SELECTOR;
    let ra = a.closest(sel).ok().flatten();
    let rb = b.closest(sel).ok().flatten();
    match (ra, rb) {
        (Some(x), Some(y)) => x.is_same_node(Some(&y)),
        (None, None) => true,
        _ => false,
    }
}

/// Captures `el`'s current DOM parent and next sibling prior to portaling.
pub(crate) fn capture_anchor(el: &web_sys::Element) -> Option<SavedDomAnchor> {
    let parent = el.parent_node()?;
    let next_sibling = el.next_sibling();
    Some(SavedDomAnchor {
        parent,
        next_sibling,
    })
}

/// Portals `toast_el` into `modal_dialog` if not already a direct child of it, stamping
/// [`PORTALED_TOAST_ATTR`] so `WebBackend` DOM reconciliation preserves it inside the modal.
/// Returns `true` if the DOM parent changed (caller should re-show `[popover]` inside `app_sync`).
pub(crate) fn portal_into_modal(
    toast_el: &web_sys::Element,
    modal_dialog: &web_sys::Element,
    saved: &mut Option<SavedDomAnchor>,
) -> bool {
    if !modal_dialog.is_connected() || toast_el.is_same_node(Some(modal_dialog)) {
        return false;
    }
    if toast_el
        .parent_node()
        .is_some_and(|p| p.is_same_node(Some(modal_dialog)))
    {
        if !is_portaled_toast(toast_el) {
            let _ = toast_el.set_attribute(PORTALED_TOAST_ATTR, "");
            mark_portaled_toast(toast_el);
        }
        return false;
    }
    if saved.is_none() {
        *saved = capture_anchor(toast_el);
    }
    if modal_dialog.append_child(toast_el).is_ok() {
        let _ = toast_el.set_attribute(PORTALED_TOAST_ATTR, "");
        mark_portaled_toast(toast_el);
        true
    } else {
        false
    }
}

/// Restores a previously portaled `toast_el` back to its saved DOM parent/sibling if connected,
/// clearing [`PORTALED_TOAST_ATTR`] so normal reconciliation resumes.
/// Returns `true` if `toast_el` was moved back in the DOM.
pub(crate) fn restore_from_portal(
    toast_el: &web_sys::Element,
    saved: &mut Option<SavedDomAnchor>,
) -> bool {
    unmark_portaled_toast(toast_el);
    let _ = toast_el.remove_attribute(PORTALED_TOAST_ATTR);
    let Some(anchor) = saved.take() else {
        return false;
    };
    if !anchor.parent.is_connected() {
        return false;
    }
    if toast_el
        .parent_node()
        .is_some_and(|p| p.is_same_node(Some(&anchor.parent)))
    {
        return false;
    }
    let valid_sibling = anchor.next_sibling.as_ref().filter(|sib| {
        sib.parent_node()
            .is_some_and(|p| p.is_same_node(Some(&anchor.parent)))
            && !sib.is_same_node(Some(toast_el))
    });
    if let Some(sib) = valid_sibling {
        anchor.parent.insert_before(toast_el, Some(sib)).is_ok()
    } else {
        anchor.parent.append_child(toast_el).is_ok()
    }
}

/// Returns `true` when `el` is a live open modal `<dialog>` (`:modal`).
pub(crate) fn is_open_modal_dialog(el: &web_sys::Element) -> bool {
    el.dyn_ref::<web_sys::HtmlDialogElement>()
        .is_some_and(|d| d.open() && d.matches(":modal").unwrap_or(false))
}
