//! Native top-layer runtime for [`HtmlSemantics`](nativeview_web_html::HtmlSemantics) overlays:
//! `<dialog>` `show()` / `showModal()` / `close()` (modality from `Accessibility::modal`),
//! `[popover]` `showPopover()` / `hidePopover()` driven by `data_nv_open`, and the native close
//! bridges (`<dialog>` `close`, `[popover]` `toggle` to `closed`) reported to the app as
//! `Custom { name: "close" }` events.
//!
//! Top-layer stack tracking, show-order stamping (`data-nv-overlay-order`), scroll-lock, toast
//! portaling, and emulated outside-press light dismiss live in [`crate::top_layer`]; close-request
//! watchers and the Chrome 120–125 Android Back history guard live in [`crate::close_watch`] and
//! [`crate::history_guard`].

/// An overlay's border box in client (viewport) coordinates.
///
/// # Examples
///
/// ```rust
/// use nativeview_web_html_web::ClientRect;
///
/// let rect = ClientRect { left: 10.0, top: 20.0, right: 110.0, bottom: 70.0 };
/// assert!(rect.contains(50.0, 40.0));
/// assert!(!rect.contains(5.0, 40.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientRect {
    /// Left edge in viewport pixels.
    pub left: f64,
    /// Top edge in viewport pixels.
    pub top: f64,
    /// Right edge in viewport pixels.
    pub right: f64,
    /// Bottom edge in viewport pixels.
    pub bottom: f64,
}

impl ClientRect {
    /// Returns `true` when client coordinates `(x, y)` lie inside (or on the border of) this box.
    #[inline]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

#[cfg(target_arch = "wasm32")]
pub use crate::top_layer::emulated_light_dismiss_count;
#[cfg(target_arch = "wasm32")]
pub(crate) use live::{
    CLOSE_BRIDGES, CLOSE_EVENT, app_sync, cleanup_removed_overlay, close_overlay_element,
    find_scoped_in_surface, is_open, nv_sync_popover_state, sweep_native_closes,
    sync_overlay_state,
};

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::Cell;

    use nativeview_backend_web::{BridgedEvent, NativeEventBridge};
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
    use nativeview_web_html::{ClosedBy, HtmlSemantics, PopoverMode};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::wasm_bindgen;

    use crate::close_watch::{self, TopLayerKind, close_owner, live_popover_mode};
    use crate::top_layer::{OpenMode, TOP_LAYER, track};

    #[wasm_bindgen(inline_js = "
export function nv_sync_popover_state(el, open, sourceEl) {
  if (!el || !el.isConnected) return;
  try {
    if (open && typeof el.showPopover === 'function' && !el.matches(':popover-open')) {
      if (sourceEl) {
        try {
          el.showPopover({ source: sourceEl });
          return;
        } catch (_) {}
      }
      el.showPopover();
    } else if (!open && typeof el.hidePopover === 'function' && el.matches(':popover-open')) {
      el.hidePopover();
    }
  } catch (_) {}
}
export function nv_toggle_event_closed(ev) {
  return ev.newState === 'closed';
}
")]
    extern "C" {
        pub(crate) fn nv_sync_popover_state(
            el: &web_sys::Element,
            open: bool,
            source_el: Option<&web_sys::Element>,
        );
        fn nv_toggle_event_closed(ev: &web_sys::Event) -> bool;
    }

    thread_local! {
        static APP_SYNC: Cell<bool> = const { Cell::new(false) };
    }

    /// Resolves `raw_id` within `overlay_el`'s owning `[data-nv-root]` (applying `data-nv-scope`
    /// if set and skipping nested mount roots), falling back to `document.getElementById` only when
    /// `overlay_el` is outside any NV mount root.
    pub(crate) fn find_scoped_in_surface(
        overlay_el: &web_sys::Element,
        raw_id: &str,
    ) -> Option<web_sys::Element> {
        if raw_id.is_empty() {
            return None;
        }
        if let Some(root) = overlay_el
            .closest(nativeview_backend_web::document_host::MOUNT_ROOT_SELECTOR)
            .ok()
            .flatten()
        {
            let scope = root.get_attribute(nativeview_backend_web::document_host::MOUNT_ROOT_SCOPE_ATTR);
            let effective = nativeview_backend_web::id_scope::scope_dom_id(scope.as_deref(), raw_id);
            return nativeview_backend_web::find_owned_by_id(&root, &effective);
        }
        overlay_el.owner_document()?.get_element_by_id(raw_id)
    }

    /// Name of the `Custom` event a user/browser-initiated overlay close reports.
    pub(crate) const CLOSE_EVENT: &str = "close";

    /// Capture phase, delivered target-only: neither `close` nor `toggle` bubbles, so an
    /// `onclose`-less nested overlay never closes the enclosing `Dialog` / `Popover`.
    pub(crate) static CLOSE_BRIDGES: [NativeEventBridge; 3] = [
        NativeEventBridge { event: "close", capture: true, bubbles: false, map: dialog_closed },
        NativeEventBridge { event: "toggle", capture: true, bubbles: false, map: popover_closed },
        NativeEventBridge {
            event: close_watch::CLOSE_REQUEST_EVENT,
            capture: true,
            bubbles: false,
            map: close_watch::close_requested,
        },
    ];

    fn dialog_closed(_ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        el.dyn_ref::<web_sys::HtmlDialogElement>()
            .filter(|d| !d.open())
            .and_then(|_| take_unreported_close(el))
            .map(BridgedEvent::from)
    }

    fn popover_closed(ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        (el.has_attribute("popover")
            && nv_toggle_event_closed(ev)
            && !el.matches(":popover-open").unwrap_or(false))
        .then(|| take_unreported_close(el))
        .flatten()
        .map(BridgedEvent::from)
    }

    fn take_unreported_close(el: &web_sys::Element) -> Option<&'static str> {
        TOP_LAYER.with(|cell| match cell.borrow_mut().open.iter_mut().find(|o| &o.el == el) {
            Some(o) if o.reported => None,
            Some(o) => {
                o.reported = true;
                Some(CLOSE_EVENT)
            }
            None => Some(CLOSE_EVENT),
        })
    }

    /// [`nativeview_backend_web::NativeEventSweep`]: reports `close` for every tracked overlay inside
    /// `root` the browser closed whose close is not reported yet. Allocation-free.
    pub(crate) fn sweep_native_closes(
        root: &web_sys::Element,
        report: &mut dyn FnMut(&web_sys::Element, &'static str, bool),
    ) {
        if APP_SYNC.get() {
            return;
        }
        TOP_LAYER.with(|cell| {
            for o in &mut cell.borrow_mut().open {
                if !o.reported && !is_open(&o.el) && nativeview_backend_web::owned_target(&o.el, root) {
                    o.reported = true;
                    report(&o.el, CLOSE_EVENT, false);
                }
            }
        });
    }

    /// Runs `f` as the app's own top-layer sync ([`sweep_native_closes`] stays quiet).
    pub(crate) fn app_sync<R>(f: impl FnOnce() -> R) -> R {
        let outer = APP_SYNC.replace(true);
        let out = f();
        APP_SYNC.set(outer);
        out
    }

    /// Applies `node`'s `HtmlSemantics` + `Overlay` open/modal state to its live `<dialog>` /
    /// `[popover]` element.
    pub(crate) fn sync_overlay_state(store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        app_sync(|| apply_overlay_state(store, node, el));
    }

    fn apply_overlay_state(store: &NodeStore, node: NodeId, el: &web_sys::Element) {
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
            let open = overlay_open.unwrap_or(row.open());
            sync_dialog_open_state(dialog, open, modal);
            let native_any = row.closed_by() == Some(ClosedBy::Any);
            let light_dismiss = native_any
                || overlay
                    .as_ref()
                    .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            let caps = nativeview_backend_web::web_caps();
            let emulated =
                light_dismiss && !(native_any && caps.has(nativeview_backend_web::WebCap::DialogClosedBy));
            let escapable = overlay.as_ref().map_or_else(
                || row.closed_by().map_or(modal, |cb| cb != ClosedBy::None),
                |ov| ov.options().closes_on_escape(),
            );
            let close = close_owner(TopLayerKind::Dialog, escapable, modal, caps);
            track(
                el,
                open.then_some(OpenMode {
                    light_dismiss,
                    modal,
                    toast: false,
                    emulated,
                    close,
                    plain: false,
                }),
                "",
            );
        } else if row.popover().is_some() {
            if super::should_preserve_native_auto_popover(
                overlay.is_some(),
                row.popover(),
                row.data_nv_open(),
                el.has_attribute("data-nv-opened"),
            ) {
                track(el, None, "");
                return;
            }
            let anchor_id = overlay.as_ref().map(|ov| ov.anchor_id()).unwrap_or("");
            let want_open = overlay_open.unwrap_or(row.data_nv_open());
            let was_opened = popover_was_opened(el);
            let light_dismiss = overlay
                .as_ref()
                .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            let emulated = light_dismiss && row.popover() == Some(PopoverMode::Manual);
            let caps = nativeview_backend_web::web_caps();
            let live_mode = row.popover().map_or(PopoverMode::Manual, |m| live_popover_mode(m, caps));
            let escapable = overlay
                .as_ref()
                .map_or(live_mode != PopoverMode::Manual, |ov| ov.options().closes_on_escape());
            let close = close_owner(TopLayerKind::Popover(live_mode), escapable, false, caps);
            let toast = overlay
                .as_ref()
                .is_some_and(|ov| ov.layer() == OverlayLayer::Toast);
            let anchor_el = want_open
                .then(|| find_scoped_in_surface(el, anchor_id))
                .flatten();
            nv_sync_popover_state(el, want_open, anchor_el.as_ref());
            let mode = OpenMode {
                light_dismiss,
                modal: false,
                toast,
                emulated,
                close,
                plain: false,
            };
            track(el, want_open.then_some(mode), anchor_id);
            if want_open {
                let _ = el.set_attribute("data-nv-opened", "true");
            } else if was_opened {
                let _ = el.remove_attribute("data-nv-opened");
            }
        }
    }

    const AUTOFOCUS_SELECTOR: &str = "[autofocus]:not([disabled]):not([hidden])";

    fn focus_dialog_autofocus(dialog: &web_sys::HtmlDialogElement) {
        if let Ok(Some(t)) = dialog.query_selector(AUTOFOCUS_SELECTOR)
            && let Some(h) = t.dyn_ref::<web_sys::HtmlElement>()
        {
            let _ = h.focus();
        }
    }

    fn popover_was_opened(el: &web_sys::Element) -> bool {
        el.has_attribute("data-nv-opened") || el.matches(":popover-open").unwrap_or(false)
    }

    /// Closes an open `<dialog>` or `[popover]` before its DOM node unmounts.
    pub(crate) fn cleanup_removed_overlay(el: &web_sys::Element) {
        app_sync(|| close_removed_overlay(el));
    }

    fn close_removed_overlay(el: &web_sys::Element) {
        track(el, None, "");
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            let was_opened = dialog.open() || dialog.has_attribute("data-nv-opened");
            if dialog.open() {
                dialog.close();
            }
            if was_opened {
                let _ = dialog.remove_attribute("data-nv-opened");
            }
        } else if el.has_attribute("popover") && popover_was_opened(el) {
            nv_sync_popover_state(el, false, None);
            let _ = el.remove_attribute("data-nv-opened");
        }
    }

    fn sync_dialog_open_state(dialog: &web_sys::HtmlDialogElement, open: bool, modal: bool) {
        if !dialog.is_connected() {
            return;
        }
        if !open {
            let was_opened = dialog.open() || dialog.has_attribute("data-nv-opened");
            if dialog.open() {
                dialog.close();
            }
            if was_opened {
                let _ = dialog.remove_attribute("data-nv-opened");
            }
            return;
        }
        let is_modal = dialog.matches(":modal").unwrap_or(false);
        if modal && !is_modal {
            if dialog.open() {
                dialog.close();
            }
            let _ = dialog.show_modal();
            let _ = dialog.set_attribute("data-nv-opened", "true");
            focus_dialog_autofocus(dialog);
        } else if !modal && is_modal {
            dialog.close();
            dialog.show();
            let _ = dialog.set_attribute("data-nv-opened", "true");
            focus_dialog_autofocus(dialog);
        } else if !dialog.open() {
            dialog.show();
            let _ = dialog.set_attribute("data-nv-opened", "true");
            focus_dialog_autofocus(dialog);
        }
    }

    /// Whether the browser shows `el` open; a plain overlay element is open while connected.
    pub(crate) fn is_open(el: &web_sys::Element) -> bool {
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            dialog.open()
        } else if el.has_attribute("popover") {
            el.matches(":popover-open").unwrap_or(false)
        } else {
            el.is_connected()
        }
    }

    /// Closes a native `<dialog>` or `[popover]` element, or dispatches `nvcloserequest` for a
    /// plain overlay (including immediately after `hidePopover()` on a promoted plain overlay).
    pub(crate) fn close_overlay_element(el: &web_sys::Element) {
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            dialog.close();
        } else if el.has_attribute("popover") {
            nv_sync_popover_state(el, false, None);
            if crate::plain_overlay::is_plain_popover(el) {
                close_watch::request_close(el);
            }
        } else {
            close_watch::request_close(el);
        }
    }
}

/// Pure native HTML `[popover]` invoker (`auto`, `manual`, or `hint`, with no `nv.overlay`,
/// `!data_nv_open`, never opened by NV): skip `hidePopover()` on connect so pre-hydration
/// user-opened popovers stay open.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn should_preserve_native_auto_popover(
    has_overlay: bool,
    popover: Option<nativeview_web_html::PopoverMode>,
    data_nv_open: bool,
    had_nv_opened_attr: bool,
) -> bool {
    !has_overlay && popover.is_some() && !data_nv_open && !had_nv_opened_attr
}

#[cfg(test)]
mod tests {
    use nativeview_web_html::PopoverMode;

    use super::should_preserve_native_auto_popover;

    #[test]
    fn preserve_native_auto_popover() {
        assert!(should_preserve_native_auto_popover(false, Some(PopoverMode::Auto), false, false));
        assert!(should_preserve_native_auto_popover(false, Some(PopoverMode::Manual), false, false));
        assert!(should_preserve_native_auto_popover(false, Some(PopoverMode::Hint), false, false));
        assert!(!should_preserve_native_auto_popover(true, Some(PopoverMode::Auto), false, false));
        assert!(!should_preserve_native_auto_popover(false, Some(PopoverMode::Auto), true, false));
        assert!(!should_preserve_native_auto_popover(false, Some(PopoverMode::Auto), false, true));
        assert!(!should_preserve_native_auto_popover(false, None, false, false));
    }
}
