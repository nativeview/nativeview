//! Live `wasm32` top-layer stack (`TOP_LAYER`), show-order stamping (`data-nv-overlay-order`),
//! scroll-lock synchronization, toast portaling, emulated outside-press light dismiss, and
//! surface-unmount pruning (`prune_disconnected_overlays`).

use std::cell::{Cell, RefCell};

use nativeview_layout::{PressOutcome, PressedOverlay, hide_popovers_until};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::close_watch::{self, CloseOwner, KeyListener, Watcher};
use crate::history_guard::HistoryGuard;
use crate::overlay::{
    ClientRect, app_sync, close_overlay_element, find_scoped_in_surface, is_open,
    nv_sync_popover_state,
};
use crate::plain_overlay::demote_plain_popover;
use crate::toast_portal::{
    SavedDomAnchor, is_open_modal_dialog, portal_into_modal, restore_from_portal, same_mount_root,
};

/// Marks an overlay whose outside press the runtime emulates; value is its anchor id.
const LIGHT_DISMISS_ATTR: &str = "data-nv-light-dismiss";
/// Monotonic top-layer show order stamped on open overlays so `nativeview-tv-web` dismisses
/// overlays in real top-layer order rather than DOM document order.
const OVERLAY_ORDER_ATTR: &str = "data-nv-overlay-order";

/// How an open overlay takes part in the light-dismiss and close-request walk.
#[derive(Clone, Copy)]
pub(crate) struct OpenMode {
    pub(crate) light_dismiss: bool,
    pub(crate) modal: bool,
    /// `OverlayLayer::Toast`: re-promoted above newly opened modals so toasts stay interactive.
    pub(crate) toast: bool,
    /// The browser does not light-dismiss it: the `pointerdown` emulation closes it.
    pub(crate) emulated: bool,
    /// Who answers a close request aimed at it ([`crate::close_watch`]).
    pub(crate) close: CloseOwner,
    /// Tracked by [`crate::plain_overlay`] (no `<dialog>` / `[popover]` `HtmlSemantics`).
    pub(crate) plain: bool,
}

/// One open overlay, in show order (the browser's top-layer order).
pub(crate) struct OpenOverlay {
    pub(crate) el: web_sys::Element,
    anchor_id: String,
    pub(crate) mode: OpenMode,
    /// Monotonic show-order sequence stamped as `data-nv-overlay-order`.
    order: u64,
    /// Its close reached the app (or there is none to report), so sweep/bridge report once.
    pub(crate) reported: bool,
    /// Its `CloseWatcher` while it is a reachable [`CloseOwner::Emulated`] overlay.
    pub(crate) watcher: Option<Watcher>,
    /// Original DOM anchor when an `OverlayLayer::Toast` is portaled into a modal `<dialog>`.
    toast_anchor: Option<SavedDomAnchor>,
}

type PointerListener = Closure<dyn Fn(web_sys::PointerEvent)>;

/// The open overlays, the `pointerdown` listener (only while emulated), the close-request
/// `keydown` listener, and the Chrome 120–125 Android Back history guard.
#[derive(Default)]
pub(crate) struct TopLayer {
    pub(crate) open: Vec<OpenOverlay>,
    next_order: u64,
    listener: Option<PointerListener>,
    pub(crate) key_listener: Option<KeyListener>,
    pub(crate) history_guard: HistoryGuard,
}

impl TopLayer {
    fn alloc_order(&mut self) -> u64 {
        self.next_order = self.next_order.saturating_add(1);
        self.next_order
    }
}

thread_local! {
    pub(crate) static TOP_LAYER: RefCell<TopLayer> = RefCell::default();
    static EMULATED_DISMISSES: Cell<u32> = const { Cell::new(0) };
}

/// Overlays the emulation closed so far: lets live probes prove the emulation closed an overlay.
pub fn emulated_light_dismiss_count() -> u32 {
    EMULATED_DISMISSES.with(Cell::get)
}

fn sync_pointer_listener(tl: &mut TopLayer) {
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
}

fn sync_scroll_lock(has_modal: bool) {
    if let Some(doc_el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let locked = doc_el.has_attribute("data-nv-scroll-locked");
        if has_modal && !locked {
            let _ = doc_el.set_attribute("data-nv-scroll-locked", "true");
        } else if !has_modal && locked {
            let _ = doc_el.remove_attribute("data-nv-scroll-locked");
        }
    }
}

fn drop_disconnected_entries(
    tl: &mut TopLayer,
) -> (Vec<(web_sys::Element, bool)>, Vec<web_sys::Element>) {
    let mut removed = Vec::new();
    let mut restored_toasts = Vec::new();
    let mut i = 0;
    while i < tl.open.len() {
        if !tl.open[i].el.is_connected() {
            if tl.open[i].toast_anchor.is_some() {
                let entry = &mut tl.open[i];
                let _ = restore_from_portal(&entry.el, &mut entry.toast_anchor);
                if entry.el.is_connected() {
                    if entry.el.has_attribute("popover") {
                        restored_toasts.push(entry.el.clone());
                    }
                    i += 1;
                    continue;
                }
            }
            let entry = tl.open.remove(i);
            removed.push((entry.el, entry.mode.plain));
        } else {
            i += 1;
        }
    }
    (removed, restored_toasts)
}

/// Drops any disconnected overlay entries on surface unmount / renderer reset (`WebTableSystem::reset`),
/// cleaning up listeners, scroll-lock, watchers, and the `HistoryGuard` sentinel.
pub(crate) fn prune_disconnected_overlays() {
    let (removed, restored_toasts, has_modal, history_action) = TOP_LAYER.with(|cell| {
        let mut tl = cell.borrow_mut();
        let (removed, restored_toasts) = drop_disconnected_entries(&mut tl);
        let has_modal = tl.open.iter().any(|o| o.mode.modal);
        sync_pointer_listener(&mut tl);
        let history_action = close_watch::sync_close_requests(&mut tl);
        (removed, restored_toasts, has_modal, history_action)
    });
    for (el, plain) in removed {
        if plain {
            demote_plain_popover(&el);
        }
        let _ = el.remove_attribute(OVERLAY_ORDER_ATTR);
        let _ = el.remove_attribute(LIGHT_DISMISS_ATTR);
    }
    app_sync(|| {
        for toast_el in restored_toasts {
            nv_sync_popover_state(&toast_el, false, None);
            nv_sync_popover_state(&toast_el, true, None);
        }
    });
    sync_scroll_lock(has_modal);
    close_watch::execute_history_action(history_action);
}

/// The mode `el` is open in, if it is.
pub(crate) fn tracked(el: &web_sys::Element) -> Option<OpenMode> {
    TOP_LAYER.with(|cell| cell.borrow().open.iter().find(|o| &o.el == el).map(|o| o.mode))
}

/// Records `el` open in `mode` (`None`: closed or removed), keeping show order, stamping
/// `data-nv-overlay-order`, mirroring the light-dismiss marker, and syncing listeners & scroll-lock.
///
/// Every node a page drops passes here, hundreds in one commit where a list gets shorter. One that is not open leaves the
/// top layer as it is, so there is nothing to bring into line.
pub(crate) fn track(el: &web_sys::Element, mode: Option<OpenMode>, anchor_id: &str) {
    if mode.is_none() && tracked(el).is_none() {
        return;
    }
    let marker = |m: Option<OpenMode>| m.is_some_and(|m| m.emulated);
    let (
        was_marked,
        marker_anchor_changed,
        order_updates,
        clear_order,
        repromote_toasts,
        has_modal,
        history_action,
        pruned,
    ) = TOP_LAYER.with(|cell| {
        let mut tl = cell.borrow_mut();
        let (pruned, restored_toasts) = drop_disconnected_entries(&mut tl);
        let at = tl.open.iter().position(|o| &o.el == el);
        let was = at.map(|i| (marker(Some(tl.open[i].mode)), tl.open[i].anchor_id != anchor_id));
        let mut order_updates: Vec<(web_sys::Element, u64)> = Vec::new();
        let mut clear_order = false;
        match (at, mode) {
            (Some(i), Some(mode)) => {
                let promoted_to_modal = !tl.open[i].mode.modal && mode.modal;
                let o = &mut tl.open[i];
                o.mode = mode;
                o.reported = !is_open(el);
                if o.anchor_id != anchor_id {
                    anchor_id.clone_into(&mut o.anchor_id);
                }
                // `showModal()` promotes a reopened dialog to the top of the browser's top layer.
                if promoted_to_modal && i + 1 < tl.open.len() {
                    let mut entry = tl.open.remove(i);
                    let ord = tl.alloc_order();
                    entry.order = ord;
                    order_updates.push((entry.el.clone(), ord));
                    tl.open.push(entry);
                }
            }
            (None, Some(mode)) => {
                let ord = tl.alloc_order();
                order_updates.push((el.clone(), ord));
                tl.open.push(OpenOverlay {
                    el: el.clone(),
                    anchor_id: anchor_id.to_owned(),
                    mode,
                    order: ord,
                    reported: !is_open(el),
                    watcher: None,
                    toast_anchor: None,
                });
            }
            (Some(i), None) => {
                let mut removed = tl.open.remove(i);
                if removed.toast_anchor.is_some() {
                    let _ = restore_from_portal(&removed.el, &mut removed.toast_anchor);
                }
                clear_order = true;
            }
            // It went with the disconnected ones above.
            (None, None) => {}
        }
        // Keep open `OverlayLayer::Toast` entries above the topmost modal and portal each toast
        // into the topmost open modal `<dialog>` in the SAME `[data-nv-root]` surface.
        let (mut toasts_to_promote, mut moved_above_modal) = (restored_toasts, Vec::new());
        let open_modals: Vec<web_sys::Element> = tl
            .open
            .iter()
            .filter(|o| o.mode.modal && is_open_modal_dialog(&o.el))
            .map(|o| o.el.clone())
            .collect();
        let mut moved = Vec::new();
        let mut i = 0;
        while i < tl.open.len() {
            if tl.open[i].mode.toast
                && tl.open[i + 1..]
                    .iter()
                    .any(|m| m.mode.modal && same_mount_root(&tl.open[i].el, &m.el))
            {
                let e = tl.open.remove(i);
                moved_above_modal.push(e.el.clone());
                moved.push(e);
            } else {
                i += 1;
            }
        }
        for mut e in moved {
            let ord = tl.alloc_order();
            e.order = ord;
            order_updates.push((e.el.clone(), ord));
            tl.open.push(e);
        }
        for o in &mut tl.open {
            if !o.mode.toast {
                continue;
            }
            let target_modal = open_modals.iter().rev().find(|dlg| same_mount_root(&o.el, dlg));
            let dom_moved = match target_modal {
                Some(dlg) => portal_into_modal(&o.el, dlg, &mut o.toast_anchor),
                None if o.toast_anchor.is_some() => restore_from_portal(&o.el, &mut o.toast_anchor),
                None => false,
            };
            if (dom_moved || moved_above_modal.iter().any(|m| m == &o.el))
                && o.el.has_attribute("popover")
                && !toasts_to_promote.iter().any(|t| t == &o.el)
            {
                toasts_to_promote.push(o.el.clone());
            }
        }
        let any_modal = tl.open.iter().any(|o| o.mode.modal);
        sync_pointer_listener(&mut tl);
        let history_action = close_watch::sync_close_requests(&mut tl);
        let (wm, mac) = was.unwrap_or((false, false));
        (
            wm,
            mac,
            order_updates,
            clear_order,
            toasts_to_promote,
            any_modal,
            history_action,
            pruned,
        )
    });
    for (p_el, p_plain) in pruned {
        if p_plain {
            demote_plain_popover(&p_el);
        }
        let _ = p_el.remove_attribute(OVERLAY_ORDER_ATTR);
        let _ = p_el.remove_attribute(LIGHT_DISMISS_ATTR);
    }
    for (ord_el, ord) in order_updates {
        let _ = ord_el.set_attribute(OVERLAY_ORDER_ATTR, &ord.to_string());
    }
    if clear_order {
        let _ = el.remove_attribute(OVERLAY_ORDER_ATTR);
    }
    close_watch::execute_history_action(history_action);
    app_sync(|| {
        for toast_el in repromote_toasts {
            nv_sync_popover_state(&toast_el, false, None);
            nv_sync_popover_state(&toast_el, true, None);
        }
    });
    sync_scroll_lock(has_modal);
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
                return PressedOverlay {
                    inside: false,
                    on_anchor: false,
                    light_dismiss: false,
                    modal: false,
                };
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
        close_overlay_element(&el);
        EMULATED_DISMISSES.with(|n| n.set(n.get() + 1));
    }
}
