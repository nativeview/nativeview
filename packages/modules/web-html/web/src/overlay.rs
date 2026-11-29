//! Native top-layer runtime for [`HtmlSemantics`](nve_web_html::HtmlSemantics) overlays:
//! `<dialog>` `show()` / `showModal()` / `close()` (modality from `Accessibility::modal`),
//! `[popover]` `showPopover()` / `hidePopover()` driven by `data_nve_open`, the emulated outside
//! press light dismiss for overlays the browser does not dismiss itself, and the native close
//! bridges (`<dialog>` `close`, `[popover]` `toggle` to `closed`) reported to the app as
//! `Custom { name: "close" }` events.
//!
//! Emulated light dismiss (`data-nve-light-dismiss`): a light-dismiss overlay whose HTML mode has
//! no browser light dismiss — a non-escapable popover (`popover="manual"`, no close watcher), a
//! backdrop-but-not-Escape `<dialog closedby="none">`, or a `closedby="any"` dialog in a browser
//! without native `closedBy` — gets its outside press here, on primary `pointerdown` (press on
//! DOWN like every native host; a drag from inside to outside never dismisses), with the same
//! "hide popovers until" rule as `nve_layout::top_layer_press` over the open overlays in show
//! order. The `pointerdown` listener exists only while such an overlay is open.

/// An overlay's border box in client (viewport) coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl ClientRect {
    #[inline]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

/// One open overlay as the light-dismiss walk sees a press: whether it contains the press, whether
/// the press is on its anchor, and its flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PressedOverlay {
    pub inside: bool,
    pub on_anchor: bool,
    pub light_dismiss: bool,
    pub modal: bool,
}

/// The "hide popovers until" walk of `nve_layout::top_layer_press` over overlays in show order
/// (back to front): the index of the backmost light-dismiss overlay the press is outside of
/// (it and every light-dismiss overlay above it close), `None` when nothing closes. Anchors need
/// no inertness check here: the browser never targets an inert anchor.
pub fn light_dismiss_from(overlays: impl DoubleEndedIterator<Item = PressedOverlay> + ExactSizeIterator) -> Option<usize> {
    let mut from = None;
    for (i, ov) in overlays.enumerate().rev() {
        if ov.inside || (ov.light_dismiss && ov.on_anchor) {
            break;
        }
        if ov.light_dismiss {
            from = Some(i);
        }
        if ov.modal {
            break;
        }
    }
    from
}

#[cfg(target_arch = "wasm32")]
pub use live::emulated_light_dismiss_count;
#[cfg(target_arch = "wasm32")]
pub(crate) use live::{CLOSE_BRIDGES, cleanup_removed_overlay, sync_overlay_state};

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::{Cell, RefCell};

    use nve_backend_web::NativeEventBridge;
    use nve_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
    use nve_store::{NodeId, NodeStore};
    use nve_web_html::{ClosedBy, HtmlSemantics, PopoverMode};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::{ClientRect, PressedOverlay, light_dismiss_from};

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
")]
    extern "C" {
        fn nve_supports_dialog_closedby() -> bool;
        fn nve_sync_popover_state(el: &web_sys::Element, open: bool, anchor_id: &str);
        fn nve_toggle_event_closed(ev: &web_sys::Event) -> bool;
    }

    /// Marks an overlay whose outside press the runtime emulates (see the module docs); the value
    /// is its anchor id (a press on the anchor toggles it through the app instead).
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
            let open = overlay_open.unwrap_or(row.open());
            sync_dialog_open_state(dialog, open, modal);
            // `closedby="any"` light-dismisses natively where `closedBy` exists; a light-dismiss
            // dialog that closes on no close request is `closedby="none"`: always emulated.
            let native_any = row.closed_by() == Some(ClosedBy::Any);
            let light_dismiss = native_any
                || overlay
                    .as_ref()
                    .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            let emulated = light_dismiss && !(native_any && nve_supports_dialog_closedby());
            track(el, open.then_some(OpenMode { light_dismiss, modal, emulated }), "");
        } else if row.popover().is_some() {
            let anchor_id = overlay.as_ref().map(|ov| ov.anchor_id()).unwrap_or("");
            let want_open = overlay_open.unwrap_or(row.data_nve_open());
            let was_opened = popover_was_opened(el);
            let active_was_inside = !want_open && focus_within(el);
            let light_dismiss = overlay
                .as_ref()
                .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            // `popover="auto"` light-dismisses natively; a light-dismiss `manual` one is emulated.
            let emulated = light_dismiss && row.popover() == Some(PopoverMode::Manual);
            nve_sync_popover_state(el, want_open, anchor_id);
            let mode = OpenMode { light_dismiss, modal: false, emulated };
            track(el, want_open.then_some(mode), anchor_id);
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
        track(el, None, "");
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

    /// How an open overlay takes part in the light-dismiss walk.
    #[derive(Clone, Copy)]
    struct OpenMode {
        light_dismiss: bool,
        modal: bool,
        /// The browser does not light-dismiss it: the `pointerdown` emulation closes it.
        emulated: bool,
    }

    /// One open overlay, in show order (the browser's top-layer order).
    struct OpenOverlay {
        el: web_sys::Element,
        anchor_id: String,
        mode: OpenMode,
    }

    type PointerListener = Closure<dyn Fn(web_sys::PointerEvent)>;

    /// The open overlays and the `pointerdown` listener that exists only while one is emulated.
    #[derive(Default)]
    struct TopLayer {
        open: Vec<OpenOverlay>,
        listener: Option<PointerListener>,
    }

    thread_local! {
        static TOP_LAYER: RefCell<TopLayer> = RefCell::default();
        static EMULATED_DISMISSES: Cell<u32> = const { Cell::new(0) };
    }

    /// Overlays the emulation closed so far: lets live probes prove the emulation (not the
    /// browser's native light dismiss) closed an overlay.
    pub fn emulated_light_dismiss_count() -> u32 {
        EMULATED_DISMISSES.with(Cell::get)
    }

    /// Records `el` open in `mode` (`None`: closed or removed), keeping show order, mirrors the
    /// emulation marker, and attaches / detaches the `pointerdown` listener on the first / last
    /// emulated overlay (zero listeners and zero per-press work otherwise).
    fn track(el: &web_sys::Element, mode: Option<OpenMode>, anchor_id: &str) {
        if mode.is_some_and(|m| m.emulated) {
            let _ = el.set_attribute(LIGHT_DISMISS_ATTR, anchor_id);
        } else {
            let _ = el.remove_attribute(LIGHT_DISMISS_ATTR);
        }
        TOP_LAYER.with(|cell| {
            let mut tl = cell.borrow_mut();
            let at = tl.open.iter().position(|o| &o.el == el);
            match (at, mode) {
                (Some(i), Some(mode)) => {
                    let o = &mut tl.open[i];
                    o.mode = mode;
                    if o.anchor_id != anchor_id {
                        anchor_id.clone_into(&mut o.anchor_id);
                    }
                }
                (None, Some(mode)) => tl.open.push(OpenOverlay {
                    el: el.clone(),
                    anchor_id: anchor_id.to_owned(),
                    mode,
                }),
                (Some(i), None) => {
                    tl.open.remove(i);
                }
                (None, None) => {}
            }
            let want = tl.open.iter().any(|o| o.mode.emulated);
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            if want && tl.listener.is_none() {
                let cb = PointerListener::new(on_pointer_down);
                let _ = doc.add_event_listener_with_callback_and_bool(
                    "pointerdown",
                    cb.as_ref().unchecked_ref(),
                    true,
                );
                tl.listener = Some(cb);
            } else if !want && let Some(cb) = tl.listener.take() {
                let _ = doc.remove_event_listener_with_callback_and_bool(
                    "pointerdown",
                    cb.as_ref().unchecked_ref(),
                    true,
                );
            }
        });
    }

    fn is_open(el: &web_sys::Element) -> bool {
        el.dyn_ref::<web_sys::HtmlDialogElement>().map_or_else(
            || el.matches(":popover-open").unwrap_or(false),
            web_sys::HtmlDialogElement::open,
        )
    }

    /// The press at client `(x, y)` on `target` lies inside `el`: within its subtree, except a hit
    /// on the element itself outside its box (a modal dialog's `::backdrop` targets the dialog).
    fn contains_press(el: &web_sys::Element, target: &web_sys::Node, (x, y): (f64, f64)) -> bool {
        if !el.contains(Some(target)) {
            return false;
        }
        if !el.is_same_node(Some(target)) {
            return true;
        }
        let r = el.get_bounding_client_rect();
        ClientRect {
            left: r.left(),
            top: r.top(),
            right: r.right(),
            bottom: r.bottom(),
        }
        .contains(x, y)
    }

    /// Primary `pointerdown` (capture, document): closes the emulated overlays the
    /// "hide popovers until" walk dismisses, front to back; the close bridges report each close.
    fn on_pointer_down(ev: web_sys::PointerEvent) {
        if ev.button() != 0 || !ev.is_primary() {
            return;
        }
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()) else {
            return;
        };
        let point = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let doc = target.owner_document();
        let dismissed: Vec<web_sys::Element> = TOP_LAYER.with(|cell| {
            let tl = cell.borrow();
            let pressed = tl.open.iter().map(|o| {
                if !is_open(&o.el) {
                    // Closed by the browser, its app sync still pending: no longer in the top layer.
                    return PressedOverlay { inside: false, on_anchor: false, light_dismiss: false, modal: false };
                }
                let on_anchor = o.mode.light_dismiss
                    && !o.anchor_id.is_empty()
                    && doc
                        .as_ref()
                        .and_then(|d| d.get_element_by_id(&o.anchor_id))
                        .is_some_and(|a| a.contains(Some(&target)));
                PressedOverlay {
                    inside: contains_press(&o.el, &target, point),
                    on_anchor,
                    light_dismiss: o.mode.light_dismiss,
                    modal: o.mode.modal,
                }
            });
            let Some(from) = light_dismiss_from(pressed) else {
                return Vec::new();
            };
            tl.open[from..]
                .iter()
                .rev()
                .filter(|o| o.mode.emulated && is_open(&o.el))
                .map(|o| o.el.clone())
                .collect()
        });
        // Closing outside the borrow: `beforetoggle` runs synchronously and may re-enter `track`.
        for el in dismissed {
            if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
                dialog.close();
            } else {
                nve_sync_popover_state(&el, false, "");
            }
            EMULATED_DISMISSES.with(|n| n.set(n.get() + 1));
        }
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
    use super::{light_dismiss_from, should_restore_focus_from_active, PressedOverlay};

    const fn ov(inside: bool, on_anchor: bool, light_dismiss: bool, modal: bool) -> PressedOverlay {
        PressedOverlay { inside, on_anchor, light_dismiss, modal }
    }
    const OUT: PressedOverlay = ov(false, false, true, false);
    const IN: PressedOverlay = ov(true, false, true, false);
    const ANCHOR: PressedOverlay = ov(false, true, true, false);
    const MANUAL: PressedOverlay = ov(false, false, false, false);

    /// The `nve_layout::top_layer_press` rule table, as the Web emulation sees it.
    #[test]
    fn light_dismiss_walk_hides_popovers_until_the_press() {
        let rows: [(&str, &[PressedOverlay], Option<usize>); 11] = [
            ("nothing open", &[], None),
            ("outside one", &[OUT], Some(0)),
            ("outside menu and submenu: both", &[OUT, OUT], Some(0)),
            ("inside the menu: the submenu only", &[IN, OUT], Some(1)),
            ("inside the submenu: nothing", &[OUT, IN], None),
            ("on the submenu's anchor: nothing", &[OUT, ANCHOR], None),
            ("manual overlay is skipped", &[OUT, MANUAL, OUT], Some(0)),
            ("backdrop of a light-dismiss modal: it and its popover", &[ov(false, false, true, true), OUT], Some(0)),
            ("a non-light-dismiss modal is the barrier", &[OUT, ov(false, false, false, true), OUT], Some(2)),
            ("inside the modal: its popover only", &[ov(true, false, true, true), OUT], Some(1)),
            ("anchor of a non-light-dismiss overlay is no stop", &[OUT, ov(false, true, false, false)], Some(0)),
        ];
        for (name, overlays, want) in rows {
            assert_eq!(light_dismiss_from(overlays.iter().copied()), want, "{name}");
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
