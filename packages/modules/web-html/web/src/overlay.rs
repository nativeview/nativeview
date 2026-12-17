//! Native top-layer runtime for [`HtmlSemantics`](nativeview_web_html::HtmlSemantics) overlays:
//! `<dialog>` `show()` / `showModal()` / `close()` (modality from `Accessibility::modal`),
//! `[popover]` `showPopover()` / `hidePopover()` driven by `data_nv_open`, the emulated outside
//! press light dismiss for overlays the browser does not dismiss itself, and the native close
//! bridges (`<dialog>` `close`, `[popover]` `toggle` to `closed`) reported to the app as
//! `Custom { name: "close" }` events.
//!
//! Close sweep: the browser closes an overlay (close watcher, light dismiss) before its DOM event
//! fires; Chromium fires a `<dialog>` `close` only at the next animation frame and a `[popover]`
//! `toggle` in a later task. Until then the element is closed and focus restored while the app
//! still holds it open, so the backend runs [`sweep_native_closes`] ahead of every key down and
//! focus change: each tracked overlay the browser closed
//! reports its `close` there or through its bridge, whichever comes first, exactly once.
//!
//! Emulated light dismiss (`data-nv-light-dismiss`): a light-dismiss overlay whose HTML mode has
//! no browser light dismiss — a non-escapable popover (`popover="manual"`, no close watcher), a
//! backdrop-but-not-Escape `<dialog closedby="none">`, or a `closedby="any"` dialog in a browser
//! without native `closedBy` — gets its outside press here, on primary `pointerdown` (press on
//! DOWN like every native host; a drag from inside to outside never dismisses), with the one
//! "hide popovers until" rule, `nativeview_layout::hide_popovers_until`, over the open overlays in show
//! order. The `pointerdown` listener exists only while such an overlay is open.
//!
//! Close requests the browser does not route itself (plain `Overlay` rows, `manual` popovers, ...)
//! follow the same show order through [`crate::close_watch`]; their `nvcloserequest` bridges into
//! the app's `close` like a native close.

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
pub use live::emulated_light_dismiss_count;
#[cfg(target_arch = "wasm32")]
pub(crate) use live::{
    CLOSE_BRIDGES, CLOSE_EVENT, OpenOverlay, TOP_LAYER, TopLayer, cleanup_removed_overlay, is_open,
    sweep_native_closes, sync_overlay_state, sync_plain_overlay, untrack_plain_overlay,
};

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::{Cell, RefCell};

    use nativeview_backend_web::{BridgedEvent, NativeEventBridge};
    use nativeview_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_web_html::{ClosedBy, HtmlSemantics, PopoverMode};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use nativeview_layout::{PressOutcome, PressedOverlay, hide_popovers_until};

    use super::ClientRect;
    use crate::close_watch::{
        self, CloseOwner, KeyListener, TopLayerKind, Watcher, close_owner, live_popover_mode,
    };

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
        fn nv_sync_popover_state(
            el: &web_sys::Element,
            open: bool,
            source_el: Option<&web_sys::Element>,
        );
        fn nv_toggle_event_closed(ev: &web_sys::Event) -> bool;
    }

    /// Resolves `raw_id` within `overlay_el`'s owning `[data-nv-root]` (applying `data-nv-scope`
    /// if set and skipping nested mount roots), falling back to `document.getElementById` only when
    /// `overlay_el` is outside any NV mount root.
    fn find_scoped_in_surface(overlay_el: &web_sys::Element, raw_id: &str) -> Option<web_sys::Element> {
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

    /// Marks an overlay whose outside press the runtime emulates (see the module docs); the value
    /// is its anchor id (a press on the anchor toggles it through the app instead).
    const LIGHT_DISMISS_ATTR: &str = "data-nv-light-dismiss";

    /// Name of the `Custom` event a user/browser-initiated overlay close reports.
    pub(crate) const CLOSE_EVENT: &str = "close";

    /// Capture phase, delivered target-only: neither `close` nor `toggle` bubbles, so an
    /// `onclose`-less nested overlay never closes the enclosing `Dialog` / `Popover`.
    pub(crate) static CLOSE_BRIDGES: [NativeEventBridge; 3] = [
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
        NativeEventBridge {
            event: close_watch::CLOSE_REQUEST_EVENT,
            capture: true,
            bubbles: false,
            map: close_watch::close_requested,
        },
    ];

    /// `close` is queued as a task, so a programmatic `close()` immediately followed by
    /// `show()` / `showModal()` (modality changes) finds the dialog open again: not a close.
    fn dialog_closed(_ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        el.dyn_ref::<web_sys::HtmlDialogElement>()
            .filter(|d| !d.open())
            .and_then(|_| take_unreported_close(el))
            .map(BridgedEvent::from)
    }

    /// `[popover]` `toggle` to `closed` (light dismiss, `Esc`, `popovertargetaction=hide`); a
    /// `<details>` `toggle` or a popover reopened before the task ran is ignored.
    fn popover_closed(ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        (el.has_attribute("popover")
            && nv_toggle_event_closed(ev)
            && !el.matches(":popover-open").unwrap_or(false))
        .then(|| take_unreported_close(el))
        .flatten()
        .map(BridgedEvent::from)
    }

    /// The bridged close of `el`, unless [`sweep_native_closes`] already reported it; a tracked
    /// overlay counts as reported from here on. An untracked element (an app-driven `close()`
    /// echo, an invoker-opened dialog) always reports: the app's `CloseLatch` drops echoes.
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
    /// `root` the browser closed whose close is not reported yet (see the module docs). Skipped
    /// while the app's own sync opens or closes overlays ([`app_sync`]): those closes are the
    /// app's, and the focus moves they cause run listeners that sweep. Allocation-free.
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
    fn app_sync<R>(f: impl FnOnce() -> R) -> R {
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
            // `closedby="any"` light-dismisses natively where `closedBy` exists; a light-dismiss
            // dialog that closes on no close request is `closedby="none"`: always emulated.
            let native_any = row.closed_by() == Some(ClosedBy::Any);
            let light_dismiss = native_any
                || overlay
                    .as_ref()
                    .is_some_and(|ov| ov.options().light_dismiss_on(ov.layer()));
            let caps = nativeview_backend_web::web_caps();
            let emulated = light_dismiss && !(native_any && caps.has(nativeview_backend_web::WebCap::DialogClosedBy));
            // Without an `Overlay` row the attribute decides: a modal dialog without `closedby`
            // closes on a close request, a non-modal one does not.
            let escapable = overlay.as_ref().map_or_else(
                || row.closed_by().map_or(modal, |cb| cb != ClosedBy::None),
                |ov| ov.options().closes_on_escape(),
            );
            let close = close_owner(TopLayerKind::Dialog, escapable, modal, caps);
            track(el, open.then_some(OpenMode { light_dismiss, modal, emulated, close, plain: false }), "");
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
            // `popover="auto"` light-dismisses natively; a light-dismiss `manual` one is emulated.
            let emulated = light_dismiss && row.popover() == Some(PopoverMode::Manual);
            let caps = nativeview_backend_web::web_caps();
            let live_mode = row.popover().map_or(PopoverMode::Manual, |m| live_popover_mode(m, caps));
            let escapable = overlay
                .as_ref()
                .map_or(live_mode != PopoverMode::Manual, |ov| ov.options().closes_on_escape());
            let close = close_owner(TopLayerKind::Popover(live_mode), escapable, false, caps);
            let anchor_el = want_open
                .then(|| find_scoped_in_surface(el, anchor_id))
                .flatten();
            nv_sync_popover_state(el, want_open, anchor_el.as_ref());
            let mode = OpenMode { light_dismiss, modal: false, emulated, close, plain: false };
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
        if let Ok(Some(target)) = dialog.query_selector(AUTOFOCUS_SELECTOR)
            && let Some(html_el) = target.dyn_ref::<web_sys::HtmlElement>()
        {
            let _ = html_el.focus();
        }
    }

    /// Whether a `[popover]` was shown by NV (or is open in the top layer).
    fn popover_was_opened(el: &web_sys::Element) -> bool {
        el.has_attribute("data-nv-opened") || el.matches(":popover-open").unwrap_or(false)
    }

    /// Closes an open `<dialog>` or `[popover]` before its DOM node unmounts. Focus return is
    /// handled centrally by shared runtime focus-unmount recovery (`[INV:focus-unmount-recovery]`).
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

    /// `showModal()` / `show()` / `close()`. A disconnected dialog is left untouched (an `open`
    /// attribute would show it non-modally once inserted; `showModal()` throws): the commit
    /// re-syncs it in Step 6 once it is connected, moved, or retagged.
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
            // A non-modal (or SSR-adopted `<dialog open>`) dialog reopens in the top layer.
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

    /// How an open overlay takes part in the light-dismiss walk.
    #[derive(Clone, Copy)]
    pub(crate) struct OpenMode {
        light_dismiss: bool,
        modal: bool,
        /// The browser does not light-dismiss it: the `pointerdown` emulation closes it.
        emulated: bool,
        /// Who answers a close request aimed at it ([`crate::close_watch`]).
        pub(crate) close: CloseOwner,
        /// Tracked by [`sync_plain_overlay`] (no `<dialog>` / `[popover]` element).
        plain: bool,
    }

    /// One open overlay, in show order (the browser's top-layer order).
    pub(crate) struct OpenOverlay {
        pub(crate) el: web_sys::Element,
        anchor_id: String,
        pub(crate) mode: OpenMode,
        /// Its close reached the app (or there is none to report: the sync left it natively
        /// closed, e.g. disconnected), so neither the sweep nor its bridge reports another.
        reported: bool,
        /// Its `CloseWatcher` while it is a reachable [`CloseOwner::Emulated`] overlay.
        pub(crate) watcher: Option<Watcher>,
    }

    type PointerListener = Closure<dyn Fn(web_sys::PointerEvent)>;

    /// The open overlays, the `pointerdown` listener that exists only while one is emulated, and
    /// the close-request `keydown` listener ([`ClosePlan::listen`]).
    #[derive(Default)]
    pub(crate) struct TopLayer {
        pub(crate) open: Vec<OpenOverlay>,
        listener: Option<PointerListener>,
        pub(crate) key_listener: Option<KeyListener>,
    }

    thread_local! {
        pub(crate) static TOP_LAYER: RefCell<TopLayer> = RefCell::default();
        static APP_SYNC: Cell<bool> = const { Cell::new(false) };
        static EMULATED_DISMISSES: Cell<u32> = const { Cell::new(0) };
    }

    /// Overlays the emulation closed so far: lets live probes prove the emulation (not the
    /// browser's native light dismiss) closed an overlay.
    pub fn emulated_light_dismiss_count() -> u32 {
        EMULATED_DISMISSES.with(Cell::get)
    }

    /// Records `el` open in `mode` (`None`: closed or removed), keeping show order, mirrors the
    /// emulation marker, and attaches / detaches the `pointerdown` listener on the first / last
    /// emulated overlay (zero listeners and zero per-press work otherwise). A sync that changes
    /// neither the marker nor the listener touches no DOM.
    fn track(el: &web_sys::Element, mode: Option<OpenMode>, anchor_id: &str) {
        let marker = |m: Option<OpenMode>| m.is_some_and(|m| m.emulated);
        let (was_marked, marker_anchor_changed) = TOP_LAYER.with(|cell| {
            let mut tl = cell.borrow_mut();
            let at = tl.open.iter().position(|o| &o.el == el);
            let was = at.map(|i| (marker(Some(tl.open[i].mode)), tl.open[i].anchor_id != anchor_id));
            match (at, mode) {
                (Some(i), Some(mode)) => {
                    let o = &mut tl.open[i];
                    o.mode = mode;
                    o.reported = !is_open(el);
                    if o.anchor_id != anchor_id {
                        anchor_id.clone_into(&mut o.anchor_id);
                    }
                }
                (None, Some(mode)) => tl.open.push(OpenOverlay {
                    el: el.clone(),
                    anchor_id: anchor_id.to_owned(),
                    mode,
                    reported: !is_open(el),
                    watcher: None,
                }),
                (Some(i), None) => {
                    tl.open.remove(i);
                }
                (None, None) => {}
            }
            let want = tl.open.iter().any(|o| o.mode.emulated);
            if want != tl.listener.is_some()
                && let Some(doc) = web_sys::window().and_then(|w| w.document())
            {
                if let Some(cb) = tl.listener.take() {
                    let _ = doc.remove_event_listener_with_callback_and_bool(
                        "pointerdown",
                        cb.as_ref().unchecked_ref(),
                        true,
                    );
                } else {
                    let cb = PointerListener::new(on_pointer_down);
                    let _ = doc.add_event_listener_with_callback_and_bool(
                        "pointerdown",
                        cb.as_ref().unchecked_ref(),
                        true,
                    );
                    tl.listener = Some(cb);
                }
            }
            close_watch::sync_close_requests(&mut tl);
            was.unwrap_or((false, false))
        });
        match (was_marked, marker(mode)) {
            (false, true) => {
                let _ = el.set_attribute(LIGHT_DISMISS_ATTR, anchor_id);
            }
            (true, true) if marker_anchor_changed => {
                let _ = el.set_attribute(LIGHT_DISMISS_ATTR, anchor_id);
            }
            (true, false) => {
                let _ = el.remove_attribute(LIGHT_DISMISS_ATTR);
            }
            _ => {}
        }
    }

    /// Whether the browser shows `el` open; a plain overlay element is open while tracked.
    pub(crate) fn is_open(el: &web_sys::Element) -> bool {
        if let Some(dialog) = el.dyn_ref::<web_sys::HtmlDialogElement>() {
            dialog.open()
        } else if el.has_attribute("popover") {
            el.matches(":popover-open").unwrap_or(false)
        } else {
            el.is_connected()
        }
    }

    /// Tracks an `Overlay` row rendered on a plain element (no `HtmlSemantics`): it takes part in
    /// close requests ([`crate::close_watch`]) and blocks the light dismiss of overlays beneath
    /// it when modal; it has no native light dismiss.
    pub(crate) fn sync_plain_overlay(open: bool, escapable: bool, modal: bool, el: &web_sys::Element) {
        let caps = nativeview_backend_web::web_caps();
        let close = close_owner(TopLayerKind::Plain, escapable, modal, caps);
        let mode = OpenMode { light_dismiss: false, modal, emulated: false, close, plain: true };
        app_sync(|| track(el, open.then_some(mode), ""));
    }

    /// Forgets a plain overlay element that unmounts or stops being an overlay; a `<dialog>` /
    /// `[popover]` the semantics system tracks is left to it.
    pub(crate) fn untrack_plain_overlay(el: &web_sys::Element) {
        let plain = TOP_LAYER.with(|cell| cell.borrow().open.iter().any(|o| &o.el == el && o.mode.plain));
        if plain {
            app_sync(|| track(el, None, ""));
        }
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
        let dismissed: Vec<web_sys::Element> = TOP_LAYER.with(|cell| {
            let tl = cell.borrow();
            let pressed = tl.open.iter().map(|o| {
                if !is_open(&o.el) {
                    // Closed by the browser, its app sync still pending: no longer in the top layer.
                    return PressedOverlay { inside: false, on_anchor: false, light_dismiss: false, modal: false };
                }
                let on_anchor = o.mode.light_dismiss
                    && !o.anchor_id.is_empty()
                    && find_scoped_in_surface(&o.el, &o.anchor_id)
                        .is_some_and(|a| a.contains(Some(&target)));
                PressedOverlay {
                    inside: contains_press(&o.el, &target, point),
                    on_anchor,
                    light_dismiss: o.mode.light_dismiss,
                    modal: o.mode.modal,
                }
            });
            let press = hide_popovers_until(pressed);
            if press.outcome != PressOutcome::LightDismiss {
                return Vec::new();
            }
            tl.open[press.dismiss_from..]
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
                nv_sync_popover_state(&el, false, None);
            }
            EMULATED_DISMISSES.with(|n| n.set(n.get() + 1));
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
