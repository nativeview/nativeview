//! Native top-layer runtime for [`HtmlSemantics`](nve_web_html::HtmlSemantics) overlays:
//! `<dialog>` `show()` / `showModal()` / `close()` (modality from `Accessibility::modal`), the
//! `closedby="any"` backdrop-click fallback for browsers without native `closedBy`,
//! `[popover]` `showPopover()` / `hidePopover()` driven by `data_nve_open`, the outside-press
//! light dismiss of `popover="manual"` overlays whose flags still light-dismiss (a non-escapable
//! popover: `manual` so it is no close watcher, see `OverlayFlags::light_dismiss_on`), and the
//! native close bridges (`<dialog>` `close`, `[popover]` `toggle` to `closed`) reported to the
//! app as `Custom { name: "close" }` events.

/// A dialog's border box in client (viewport) coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialogRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl DialogRect {
    #[inline]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

/// Pure decision for the `<dialog closedby="any">` backdrop-click fallback: closes only when the
/// browser lacks native `closedBy`, the click targeted the dialog element itself (its `::backdrop`
/// hit-tests as the dialog), and the point lies outside the dialog box.
#[inline]
pub fn should_close_dialog_on_backdrop_click(
    closedby: Option<&str>,
    supports_native_closedby: bool,
    target_is_dialog: bool,
    (x, y): (f64, f64),
    rect: DialogRect,
) -> bool {
    !supports_native_closedby
        && target_is_dialog
        && closedby.is_some_and(|v| v.trim().eq_ignore_ascii_case("any"))
        && !rect.contains(x, y)
}

#[cfg(target_arch = "wasm32")]
pub use live::backdrop_fallback_close_count;
#[cfg(target_arch = "wasm32")]
pub(crate) use live::{CLOSE_BRIDGES, cleanup_removed_overlay, intercept_click, sync_overlay_state};

#[cfg(target_arch = "wasm32")]
mod live {
    use std::sync::atomic::{AtomicU32, Ordering};

    use nve_backend_web::NativeEventBridge;
    use nve_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
    use nve_store::{NodeId, NodeStore};
    use nve_web_html::{HtmlSemantics, PopoverMode};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::{DialogRect, should_close_dialog_on_backdrop_click};

    #[wasm_bindgen(inline_js = "
export function nve_supports_dialog_closedby() {
  return typeof HTMLDialogElement !== 'undefined' && 'closedBy' in HTMLDialogElement.prototype;
}
export function nve_sync_popover_state(el, open, anchorId) {
  if (!el || !el.isConnected) return;
  try {
    if (open && typeof el.showPopover === 'function' && !el.matches(':popover-open')) {
      const src = anchorId ? document.getElementById(anchorId) : null;
      if (src) {
        try {
          el.showPopover({ source: src });
          return;
        } catch (_) {}
      }
      el.showPopover();
    } else if (!open && typeof el.hidePopover === 'function' && el.matches(':popover-open')) {
      el.hidePopover();
    }
  } catch (_) {}
}
export function nve_toggle_event_closed(ev) {
  return ev.newState === 'closed';
}
export function nve_light_dismiss_manual_popovers(target) {
  if (!(target instanceof Node)) return;
  let open;
  try {
    open = document.querySelectorAll('[data-nve-light-dismiss]:popover-open');
  } catch (_) {
    return;
  }
  for (const el of open) {
    if (el.contains(target)) continue;
    const anchorId = el.getAttribute('data-nve-light-dismiss');
    const anchor = anchorId ? document.getElementById(anchorId) : null;
    if (anchor && anchor.contains(target)) continue;
    try {
      el.hidePopover();
    } catch (_) {}
  }
}
")]
    extern "C" {
        fn nve_supports_dialog_closedby() -> bool;
        fn nve_sync_popover_state(el: &web_sys::Element, open: bool, anchor_id: &str);
        fn nve_toggle_event_closed(ev: &web_sys::Event) -> bool;
        fn nve_light_dismiss_manual_popovers(target: &wasm_bindgen::JsValue);
    }

    /// Marks a `popover="manual"` overlay whose flags light-dismiss; the value is its anchor id
    /// (a press on the anchor toggles it through the app instead).
    const LIGHT_DISMISS_ATTR: &str = "data-nve-light-dismiss";

    /// Name of the `Custom` event a user/browser-initiated overlay close reports.
    const CLOSE_EVENT: &str = "close";

    /// Capture phase, delivered target-only: neither `close` nor `toggle` bubbles, so an
    /// `onclose`-less nested overlay never closes the enclosing `Dialog` / `Popover`.
    pub(crate) static CLOSE_BRIDGES: [NativeEventBridge; 2] = [
        NativeEventBridge {
            event: "close",
            capture: true,
            bubbles: false,
            map: dialog_closed,
        },
        NativeEventBridge {
            event: "toggle",
            capture: true,
            bubbles: false,
            map: popover_closed,
        },
    ];

    /// `close` is queued as a task, so a programmatic `close()` immediately followed by
    /// `show()` / `showModal()` (modality changes) finds the dialog open again: not a close.
    fn dialog_closed(_ev: &web_sys::Event, el: &web_sys::Element) -> Option<&'static str> {
        el.dyn_ref::<web_sys::HtmlDialogElement>()
            .filter(|d| !d.open())
            .map(|_| CLOSE_EVENT)
    }

    /// `[popover]` `toggle` to `closed` (light dismiss, `Esc`, `popovertargetaction=hide`); a
    /// `<details>` `toggle` or a popover reopened before the task ran is ignored.
    fn popover_closed(ev: &web_sys::Event, el: &web_sys::Element) -> Option<&'static str> {
        (el.has_attribute("popover")
            && nve_toggle_event_closed(ev)
            && !el.matches(":popover-open").unwrap_or(false))
        .then_some(CLOSE_EVENT)
    }

    /// Applies `node`'s `HtmlSemantics` + `Overlay` open/modal state to its live `<dialog>` /
    /// `[popover]` element.
    pub(crate) fn sync_overlay_state(store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<HtmlSemantics>(node) else {
            return;
        };
        let overlay = store.try_row::<Overlay>(node);
        let overlay_open = overlay
            .as_ref()
            .map(|ov| ov.options().contains(OverlayFlags::OPEN));
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            let modal = store
                .try_row::<Accessibility>(node)
                .is_some_and(|a| a.modal())
                || overlay
                    .as_ref()
                    .is_some_and(|ov| ov.layer() == OverlayLayer::Modal);
            sync_dialog_open_state(dialog, overlay_open.unwrap_or(row.open()), modal);
        } else if row.popover().is_some() {
            let anchor_id = overlay.as_ref().map(|ov| ov.anchor_id()).unwrap_or("");
            let want_open = overlay_open.unwrap_or(row.data_nve_open());
            let was_opened = popover_was_opened(el);
            let active_was_inside = !want_open && focus_within(el);
            let emulated_light_dismiss = row.popover() == Some(PopoverMode::Manual)
                && overlay
                    .as_ref()
                    .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            if emulated_light_dismiss {
                let _ = el.set_attribute(LIGHT_DISMISS_ATTR, anchor_id);
            } else {
                let _ = el.remove_attribute(LIGHT_DISMISS_ATTR);
            }
            nve_sync_popover_state(el, want_open, anchor_id);
            if want_open {
                let _ = el.set_attribute("data-nve-opened", "true");
            } else if was_opened {
                let _ = el.remove_attribute("data-nve-opened");
                restore_overlay_focus(el, active_was_inside);
            }
        }
    }

    const AUTOFOCUS_SELECTOR: &str = "[autofocus]:not([disabled]):not([hidden])";

    fn focus_dialog_autofocus(dialog: &web_sys::HtmlDialogElement) {
        if let Ok(Some(target)) = dialog.query_selector(AUTOFOCUS_SELECTOR)
            && let Some(html_el) = target.dyn_ref::<web_sys::HtmlElement>()
        {
            let _ = html_el.focus();
        }
    }

    /// Whether the document's focused element is `el` or inside it.
    fn focus_within(el: &web_sys::Element) -> bool {
        el.owner_document()
            .and_then(|d| d.active_element())
            .is_some_and(|a| el.contains(Some(&a)))
    }

    /// Whether a `[popover]` was shown by NVE (or is open in the top layer).
    fn popover_was_opened(el: &web_sys::Element) -> bool {
        el.has_attribute("data-nve-opened") || el.matches(":popover-open").unwrap_or(false)
    }

    /// Restores focus to the element referenced by `data-nve-return-focus` when a `<dialog>` or
    /// `[popover]` closes or unmounts, unless focus has already intentionally moved to another
    /// interactive element outside the overlay.
    fn restore_overlay_focus(overlay_el: &web_sys::Element, active_was_inside: bool) {
        let Some(target_id) = overlay_el.get_attribute("data-nve-return-focus") else {
            return;
        };
        if target_id.is_empty() {
            return;
        }
        let Some(doc) = overlay_el.owner_document() else {
            return;
        };
        let active = doc.active_element();
        let active_tag = active.as_ref().map(|el| el.tag_name());
        let active_inside = active_was_inside
            || active
                .as_ref()
                .is_some_and(|el| overlay_el.contains(Some(el)));
        if !super::should_restore_focus_from_active(active_tag.as_deref(), active_inside) {
            return;
        }
        let target = doc.get_element_by_id(&target_id).or_else(|| {
            if target_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                doc.query_selector(&format!("[data-testid=\"{target_id}\"]"))
                    .ok()
                    .flatten()
            } else {
                None
            }
        });
        if let Some(html_el) = target.and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
            let _ = html_el.focus();
        }
    }

    /// Closes an open `<dialog>` or `[popover]` and restores focus before its DOM node unmounts.
    pub(crate) fn cleanup_removed_overlay(el: &web_sys::Element) {
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            let was_opened = dialog.open() || dialog.has_attribute("data-nve-opened");
            let active_was_inside = focus_within(dialog);
            if dialog.open() {
                dialog.close();
            }
            if was_opened {
                let _ = dialog.remove_attribute("data-nve-opened");
                restore_overlay_focus(dialog.as_ref(), active_was_inside);
            }
        } else if el.has_attribute("popover") {
            let was_opened = popover_was_opened(el);
            let active_was_inside = focus_within(el);
            if was_opened {
                nve_sync_popover_state(el, false, "");
                let _ = el.remove_attribute("data-nve-opened");
                restore_overlay_focus(el, active_was_inside);
            }
        }
    }

    /// `showModal()` / `show()` / `close()`. A disconnected dialog is left untouched (an `open`
    /// attribute would show it non-modally once inserted; `showModal()` throws): the commit
    /// re-syncs it in Step 6 once it is connected, moved, or retagged.
    fn sync_dialog_open_state(dialog: &web_sys::HtmlDialogElement, open: bool, modal: bool) {
        if !dialog.is_connected() {
            return;
        }
        if !open {
            let was_opened = dialog.open() || dialog.has_attribute("data-nve-opened");
            let active_was_inside = focus_within(dialog);
            if dialog.open() {
                dialog.close();
            }
            if was_opened {
                let _ = dialog.remove_attribute("data-nve-opened");
                restore_overlay_focus(dialog.as_ref(), active_was_inside);
            }
            return;
        }
        let is_modal = dialog.matches(":modal").unwrap_or(false);
        if modal && !is_modal {
            // A non-modal (or SSR-adopted `<dialog open>`) dialog reopens in the top layer.
            if dialog.open() {
                dialog.close();
            }
            let _ = dialog.show_modal();
            let _ = dialog.set_attribute("data-nve-opened", "true");
            focus_dialog_autofocus(dialog);
        } else if !modal && is_modal {
            dialog.close();
            dialog.show();
            let _ = dialog.set_attribute("data-nve-opened", "true");
            focus_dialog_autofocus(dialog);
        } else if !dialog.open() {
            dialog.show();
            let _ = dialog.set_attribute("data-nve-opened", "true");
            focus_dialog_autofocus(dialog);
        }
    }

    static BACKDROP_FALLBACK_CLOSES: AtomicU32 = AtomicU32::new(0);

    /// `<dialog>`s closed by the `closedby="any"` backdrop fallback so far: lets live probes
    /// prove the fallback (not the browser's native light dismiss) closed a dialog.
    pub fn backdrop_fallback_close_count() -> u32 {
        BACKDROP_FALLBACK_CLOSES.load(Ordering::Relaxed)
    }

    /// Root-delegator click hook: light-dismisses the open `[data-nve-light-dismiss]` manual
    /// popovers the click lies outside of (and outside their anchor; the `toggle` close bridge
    /// reports the close), then runs the `<dialog closedby="any">` backdrop fallback. Returns
    /// `true` when the click was consumed.
    pub(crate) fn intercept_click(ev: &web_sys::MouseEvent) -> bool {
        if let Some(target) = ev.target() {
            nve_light_dismiss_manual_popovers(target.as_ref());
        }
        try_dialog_backdrop_fallback(ev)
    }

    /// Closes an open `<dialog closedby="any">` on a backdrop hit when the browser lacks native
    /// `closedBy`. Returns `true` when it consumed the click.
    fn try_dialog_backdrop_fallback(ev: &web_sys::MouseEvent) -> bool {
        let Some(dialog) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlDialogElement>().ok())
            .filter(web_sys::HtmlDialogElement::open)
        else {
            return false;
        };
        // Cheap gates first: no layout flush unless the fallback can actually apply.
        let closedby = dialog.get_attribute("closedby");
        if closedby.is_none() || nve_supports_dialog_closedby() {
            return false;
        }
        let r = dialog.get_bounding_client_rect();
        let close = should_close_dialog_on_backdrop_click(
            closedby.as_deref(),
            false,
            true,
            (f64::from(ev.client_x()), f64::from(ev.client_y())),
            DialogRect {
                left: r.left(),
                top: r.top(),
                right: r.right(),
                bottom: r.bottom(),
            },
        );
        if close {
            dialog.close();
            BACKDROP_FALLBACK_CLOSES.fetch_add(1, Ordering::Relaxed);
        }
        close
    }
}

/// Returns `true` when closing `dialog` should restore focus to `data-nve-return-focus`:
/// only when document focus is absent, fell back to `<body>`/`<html>`, or is still inside `dialog`.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn should_restore_focus_from_active(
    active_tag: Option<&str>,
    active_inside_dialog: bool,
) -> bool {
    if active_inside_dialog {
        return true;
    }
    match active_tag {
        None => true,
        Some(tag) => tag.eq_ignore_ascii_case("BODY") || tag.eq_ignore_ascii_case("HTML"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DialogRect, should_close_dialog_on_backdrop_click as close,
        should_restore_focus_from_active,
    };

    const RECT: DialogRect = DialogRect {
        left: 100.0,
        top: 100.0,
        right: 400.0,
        bottom: 300.0,
    };

    #[test]
    fn dialog_backdrop_click_fallback_respects_closedby_and_native_support() {
        // Native `closedBy` present -> the fallback stays passive.
        assert!(!close(Some("any"), true, true, (5.0, 5.0), RECT));
        // Outside the box on the dialog target with closedby="any" (any case/whitespace) -> close.
        assert!(close(Some("any"), false, true, (12.0, 150.0), RECT));
        assert!(close(Some(" ANY "), false, true, (200.0, 350.0), RECT));
        // Inside the box, including its exact edges -> keep open.
        assert!(!close(Some("any"), false, true, (200.0, 200.0), RECT));
        assert!(!close(Some("any"), false, true, (100.0, 300.0), RECT));
        // A click on a child element (target is not the dialog) never closes.
        assert!(!close(Some("any"), false, false, (12.0, 150.0), RECT));
        // closedby="closerequest" / "none" / absent never close on a backdrop click.
        for closedby in [Some("closerequest"), Some("none"), None] {
            assert!(
                !close(closedby, false, true, (12.0, 150.0), RECT),
                "{closedby:?}"
            );
        }
    }

    #[test]
    fn restore_dialog_focus_never_clobbers_focus_moved_to_another_element() {
        assert!(should_restore_focus_from_active(None, false));
        assert!(should_restore_focus_from_active(Some("BODY"), false));
        assert!(should_restore_focus_from_active(Some("html"), false));
        assert!(should_restore_focus_from_active(Some("INPUT"), true));
        assert!(!should_restore_focus_from_active(Some("INPUT"), false));
        assert!(!should_restore_focus_from_active(Some("BUTTON"), false));
        assert!(!should_restore_focus_from_active(Some("DIALOG"), false));
    }
}
