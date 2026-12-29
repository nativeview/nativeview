//! Top-layer overlay Back dismissal (`<dialog open>`, `[popover]:popover-open`, plain
//! `[data-nv-overlay="open"]`, and ARIA modal dialogs) for the `wasm32` TV controller.

use nativeview_backend_web::wasm::document;
use wasm_bindgen::JsCast;

use crate::rules::{
    BackDialogDismissFacts, BackOverlayOutcome, BackOverlayRank, BackPlainOverlayFacts,
    back_overlay_selector, can_dismiss_popover, parse_overlay_order, pick_topmost_back_overlay,
    should_defer_plain_escape_to_web_html, should_synthetically_dismiss_back,
};

use super::{active_trap_rank, has_ancestor, laid_out, method};

/// Close-request DOM event bridged by `nativeview-web-html-web` into `Custom { name: "close" }`.
const CLOSE_REQUEST_EVENT: &str = "nvcloserequest";

enum BackCandidateAction {
    DialogDismiss(web_sys::HtmlDialogElement),
    PopoverDismiss(web_sys::Element),
    PlainDismiss {
        el: web_sys::Element,
        managed_by_web_html: bool,
    },
    Blocked,
}

fn is_rendered(el: &web_sys::Element, window: Option<&web_sys::Window>) -> bool {
    window.is_some_and(|w| laid_out(el, w))
}

fn dialog_can_dismiss(
    dialog: &web_sys::HtmlDialogElement,
    modal: bool,
    window: Option<&web_sys::Window>,
) -> bool {
    let el: &web_sys::Element = dialog.as_ref();
    let closed_by = el.get_attribute("closedby");
    BackDialogDismissFacts {
        open: dialog.open(),
        modal,
        closed_by: closed_by.as_deref(),
        inert_or_hidden: has_ancestor(el, "[inert],[hidden]"),
        rendered: is_rendered(el, window),
    }
    .can_dismiss()
}

fn query_back_overlays(
    doc: &web_sys::Document,
    supports_popover: bool,
) -> Option<web_sys::NodeList> {
    let sel = back_overlay_selector(supports_popover);
    doc.query_selector_all(sel).ok().or_else(|| {
        supports_popover
            .then(|| doc.query_selector_all(back_overlay_selector(false)).ok())
            .flatten()
    })
}

fn is_aria_modal_dialog(el: &web_sys::Element) -> bool {
    el.get_attribute("aria-modal").as_deref() == Some("true")
        && el
            .get_attribute("role")
            .is_some_and(|r| matches!(r.trim(), "dialog" | "alertdialog"))
}

fn classify_plain_overlay(
    el: &web_sys::Element,
    window: Option<&web_sys::Window>,
) -> Option<(BackCandidateAction, bool)> {
    if el.tag_name() == "DIALOG" {
        return None;
    }
    let has_popover = el.has_attribute("popover");
    let plain_promoted = el.has_attribute("data-nv-plain-popover");
    let native_manual_popover = has_popover
        && !plain_promoted
        && el
            .get_attribute("popover")
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("manual"));
    if has_popover && !plain_promoted && !native_manual_popover {
        return None;
    }
    let overlay_state = el.get_attribute("data-nv-overlay");
    let close_policy = el
        .get_attribute("data-nv-overlay-close")
        .or_else(|| el.get_attribute("closedby"));
    let aria_modal_dialog = is_aria_modal_dialog(el);
    let modal = aria_modal_dialog
        || el.get_attribute("aria-modal").as_deref() == Some("true")
        || el
            .get_attribute("data-nv-focus-trap")
            .is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"));
    let facts = BackPlainOverlayFacts {
        overlay_state: overlay_state.as_deref(),
        close_policy: close_policy.as_deref(),
        modal,
        aria_modal_dialog,
        native_manual_popover,
        inert_or_hidden: has_ancestor(el, "[inert],[hidden]"),
        rendered: is_rendered(el, window),
    };
    if facts.can_dismiss() {
        let managed_by_web_html = should_defer_plain_escape_to_web_html(
            el.has_attribute("data-nv-overlay-order"),
            plain_promoted,
        );
        Some((
            BackCandidateAction::PlainDismiss {
                el: el.clone(),
                managed_by_web_html,
            },
            modal,
        ))
    } else if facts.blocks_back() {
        Some((BackCandidateAction::Blocked, true))
    } else {
        None
    }
}

fn classify_candidate(
    el: &web_sys::Element,
    window: Option<&web_sys::Window>,
    supports_popover: bool,
) -> Option<(BackCandidateAction, bool, u8)> {
    if el.tag_name() == "DIALOG" {
        let dialog = el.dyn_ref::<web_sys::HtmlDialogElement>()?;
        let is_modal = active_trap_rank(el, window, None).is_some();
        if dialog_can_dismiss(dialog, is_modal, window) {
            return Some((
                BackCandidateAction::DialogDismiss(dialog.clone()),
                is_modal,
                if is_modal { 2 } else { 0 },
            ));
        }
        return is_modal.then_some((BackCandidateAction::Blocked, true, 2));
    }
    if let Some((action, is_modal)) = classify_plain_overlay(el, window) {
        return Some((action, is_modal, if is_modal { 2 } else { 1 }));
    }
    if supports_popover
        && el.matches("[popover]:popover-open").unwrap_or(false)
        && is_rendered(el, window)
        && can_dismiss_popover(
            el.get_attribute("popover").as_deref(),
            has_ancestor(el, "[inert],[hidden]"),
        )
    {
        return Some((BackCandidateAction::PopoverDismiss(el.clone()), false, 1));
    }
    None
}

/// Returns `true` when at least one open `<dialog>`, `[popover]`, plain `[data-nv-overlay=open]`,
/// or ARIA modal dialog currently claims Back (dismissible or blocking).
pub(crate) fn has_open_back_overlay() -> bool {
    let Some(doc) = document() else {
        return false;
    };
    let window = web_sys::window();
    let supports_popover =
        nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::Popover);
    let Some(list) = query_back_overlays(&doc, supports_popover) else {
        return false;
    };
    (0..list.length()).any(|i| {
        list.item(i)
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| classify_candidate(&el, window.as_ref(), supports_popover).is_some())
    })
}

/// Evaluates top-layer overlays (`<dialog open>`, `[popover]:popover-open`, plain
/// `[data-nv-overlay="open"]`, and ARIA modal dialogs) in ONE unified DOM query, ranking by
/// `data-nv-overlay-order` and falling back to modal-nesting and unified DOM document order.
pub(crate) fn handle_back_overlay(key: &str) -> BackOverlayOutcome {
    let Some(doc) = document() else {
        return BackOverlayOutcome::NoOverlay;
    };
    let window = web_sys::window();
    let synthetic = should_synthetically_dismiss_back(key);
    let supports_popover =
        nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::Popover);

    let Some(list) = query_back_overlays(&doc, supports_popover) else {
        return BackOverlayOutcome::NoOverlay;
    };

    let mut modal_containers: Vec<web_sys::Element> = Vec::new();
    let mut candidates: Vec<(web_sys::Element, BackCandidateAction, u8, usize)> = Vec::new();

    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else {
            continue;
        };
        let Some((action, is_modal, base_tier)) =
            classify_candidate(&el, window.as_ref(), supports_popover)
        else {
            continue;
        };
        if is_modal {
            modal_containers.push(el.clone());
        }
        candidates.push((el, action, base_tier, i as usize));
    }

    let mut ranks: Vec<BackOverlayRank> = Vec::with_capacity(candidates.len());
    let mut actions: Vec<BackCandidateAction> = Vec::with_capacity(candidates.len());
    for (el, action, base_tier, dom_idx) in candidates {
        let inside_modal = modal_containers
            .iter()
            .any(|m| m != &el && m.contains(Some(&el)));
        let tier = if inside_modal { 3 } else { base_tier };
        let order = parse_overlay_order(el.get_attribute("data-nv-overlay-order").as_deref());
        ranks.push(BackOverlayRank::new(order, tier, dom_idx));
        actions.push(action);
    }

    let Some(best_idx) = pick_topmost_back_overlay(&ranks) else {
        return BackOverlayOutcome::NoOverlay;
    };
    match &actions[best_idx] {
        BackCandidateAction::Blocked => BackOverlayOutcome::BlockedByModal,
        BackCandidateAction::DialogDismiss(dialog) => {
            if !synthetic {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            dialog.close();
            BackOverlayOutcome::Dismissed
        }
        BackCandidateAction::PopoverDismiss(el) => {
            if !synthetic {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            if let Some(hide) = method(el, "hidePopover")
                && hide.call0(el).is_ok()
            {
                BackOverlayOutcome::Dismissed
            } else {
                BackOverlayOutcome::NoOverlay
            }
        }
        BackCandidateAction::PlainDismiss {
            el,
            managed_by_web_html,
        } => {
            if !synthetic && *managed_by_web_html {
                return BackOverlayOutcome::DeferNativeEscape;
            }
            if let Ok(ev) = web_sys::Event::new(CLOSE_REQUEST_EVENT)
                && el.dispatch_event(&ev).is_ok()
            {
                BackOverlayOutcome::Dismissed
            } else {
                BackOverlayOutcome::NoOverlay
            }
        }
    }
}
