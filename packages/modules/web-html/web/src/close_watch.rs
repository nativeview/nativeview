//! Close requests for the overlays the browser does not watch itself ([INV:close-request-single-path]).
//!
//! The Web scene is the DOM top layer, so the browser's close watchers route `Escape`, the Android
//! back gesture and other platform close requests to `<dialog>` and `popover="auto"` / `"hint"`
//! natively, in show order, and the close bridges report each close. An open overlay the browser
//! does not watch — a plain `Overlay` row without `HtmlSemantics`, a `popover="manual"` one, a
//! non-modal `<dialog>` without `closedBy` support, a hint popover where `popover="hint"` is not
//! supported — gets the same behavior here, by [`CloseOwner`]:
//!
//! - Where `CloseWatcher` exists ([`WebCap::CloseWatcher`]), each reachable [`CloseOwner::Emulated`]
//!   overlay owns a `CloseWatcher`, created when it opens, so it sits in the browser's own close
//!   watcher stack in show order next to native dialogs and popovers. Its `close` reports `close`
//!   to the app (`Custom { name: "close" }`, target-only); an overlay the app keeps open gets a new
//!   watcher after the app ran.
//! - Elsewhere one `window` `keydown` listener (bubble phase, after the document's key dispatcher)
//!   runs the HTML close request steps for `Escape`: a key the app did not `preventDefault()` closes
//!   the topmost close-request owner when it is emulated.
//!
//! A non-escapable modal ([`CloseOwner::Blocks`]) swallows the request, as natively: no watcher
//! exists beneath it, and its `Escape` is `preventDefault()`ed (a `<dialog closedby="none">` in a
//! browser without `closedBy` would otherwise close).
//!
//! The engine's `back_handler` scene fact (a live `KeyDown` listener that may consume Back) has no
//! Web watcher: a `CloseWatcher` consumes the close request it receives, so it cannot hand an
//! unconsumed Back to browser history. Web routes navigate through history instead.

use nativeview_backend_web::{WebCap, WebCaps};
use nativeview_web_html::PopoverMode;

/// The element kind an open overlay renders as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TopLayerKind {
    /// `<dialog>`.
    Dialog,
    /// `[popover]` in the live mode (`hint` is written `manual` where unsupported).
    Popover(PopoverMode),
    /// An `Overlay` row on a plain element (no `HtmlSemantics`).
    Plain,
}

/// Who answers a close request aimed at one open overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseOwner {
    /// Not a close-request owner (non-escapable, non-modal): the request passes it.
    Ignore,
    /// The browser's own close watcher closes it.
    Native,
    /// Escapable, but the browser does not watch it: this module does.
    Emulated,
    /// A non-escapable modal: swallows the request.
    Blocks,
}

/// The close-request owner of an open overlay of `kind`.
pub(crate) fn close_owner(kind: TopLayerKind, escapable: bool, modal: bool, caps: WebCaps) -> CloseOwner {
    if !escapable {
        return if modal { CloseOwner::Blocks } else { CloseOwner::Ignore };
    }
    let native = match kind {
        TopLayerKind::Dialog => modal || caps.has(WebCap::DialogClosedBy),
        TopLayerKind::Popover(PopoverMode::Auto) => true,
        TopLayerKind::Popover(PopoverMode::Hint) => caps.has(WebCap::PopoverHint),
        TopLayerKind::Popover(PopoverMode::Manual) | TopLayerKind::Plain => false,
    };
    if native { CloseOwner::Native } else { CloseOwner::Emulated }
}

/// The popover mode to write live: `hint` becomes an explicit `manual` where the browser does not
/// support it (an unknown value would parse as `manual` anyway), so the DOM states what runs.
pub(crate) fn live_popover_mode(mode: PopoverMode, caps: WebCaps) -> PopoverMode {
    if mode == PopoverMode::Hint && !caps.has(WebCap::PopoverHint) {
        PopoverMode::Manual
    } else {
        mode
    }
}

/// What an `Escape` the app did not `preventDefault()` does, without `CloseWatcher`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyOwner {
    /// Nothing here owns it (a native watcher or nothing at all).
    Pass,
    /// Close the emulated overlay at this show-order index.
    Close(usize),
    /// A non-escapable modal swallows it.
    Swallow,
}

/// Close-request routing over the open overlays' owners in show order (last = topmost).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClosePlan {
    /// Overlays below this index sit beneath a non-escapable modal: they own no watcher.
    pub(crate) reachable_from: usize,
    /// The topmost overlay that owns close requests.
    pub(crate) key: KeyOwner,
    /// Whether the `keydown` listener must exist.
    pub(crate) listen: bool,
}

impl ClosePlan {
    /// Plans `owners` (show order) for a browser with or without `CloseWatcher`.
    pub(crate) fn new(owners: &[CloseOwner], close_watcher: bool) -> Self {
        let reachable_from = owners
            .iter()
            .rposition(|&o| o == CloseOwner::Blocks)
            .map_or(0, |i| i + 1);
        let key = match owners.iter().enumerate().rev().find(|&(_, &o)| o != CloseOwner::Ignore) {
            Some((_, CloseOwner::Blocks)) => KeyOwner::Swallow,
            Some((i, CloseOwner::Emulated)) if !close_watcher => KeyOwner::Close(i),
            _ => KeyOwner::Pass,
        };
        let listen = owners.iter().enumerate().any(|(i, &o)| {
            o == CloseOwner::Blocks || (!close_watcher && o == CloseOwner::Emulated && i >= reachable_from)
        });
        Self { reachable_from, key, listen }
    }

    /// Whether the overlay at `index` with `owner` owns a `CloseWatcher`.
    pub(crate) fn watches(&self, index: usize, owner: CloseOwner, close_watcher: bool) -> bool {
        close_watcher && owner == CloseOwner::Emulated && index >= self.reachable_from
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::{CLOSE_REQUEST_EVENT, KeyListener, Watcher, close_requested, sync_close_requests};

#[cfg(target_arch = "wasm32")]
mod live {
    use nativeview_backend_web::{BridgedEvent, WebCap, web_caps};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::{ClosePlan, CloseOwner, KeyOwner};
    use crate::overlay::{CLOSE_EVENT, OpenOverlay, TOP_LAYER, TopLayer, is_open};

    /// DOM event a watcher's `close` (or the `keydown` listener) dispatches on its overlay; the
    /// overlay runtime bridges it into the app's `close`.
    pub(crate) const CLOSE_REQUEST_EVENT: &str = "nvcloserequest";

    #[wasm_bindgen(inline_js = "
export function nv_close_watcher(el) {
  const w = new CloseWatcher();
  w.onclose = () => { if (el.isConnected) el.dispatchEvent(new Event('nvcloserequest')); };
  return w;
}
export function nv_close_watcher_destroy(w) {
  try { w.destroy(); } catch (_) {}
}
")]
    extern "C" {
        fn nv_close_watcher(el: &web_sys::Element) -> wasm_bindgen::JsValue;
        fn nv_close_watcher_destroy(w: &wasm_bindgen::JsValue);
    }

    /// One `CloseWatcher`, destroyed on drop.
    pub(crate) struct Watcher(wasm_bindgen::JsValue);

    impl Drop for Watcher {
        fn drop(&mut self) {
            nv_close_watcher_destroy(&self.0);
        }
    }

    /// A new `CloseWatcher` for `el` (grouped with the previous one when created without user
    /// activation, per the HTML anti-abuse rule).
    pub(crate) fn create_watcher(el: &web_sys::Element) -> Watcher {
        Watcher(nv_close_watcher(el))
    }

    /// Reports a close request on `el` through the overlay runtime's bridge.
    pub(crate) fn request_close(el: &web_sys::Element) {
        if let Ok(ev) = web_sys::Event::new(CLOSE_REQUEST_EVENT) {
            let _ = el.dispatch_event(&ev);
        }
    }

    /// An `Escape` key down that is a close request: not handled by the app or the page
    /// (`defaultPrevented`), not composing, not repeated, without modifiers.
    pub(crate) fn is_close_request_keydown(ev: &web_sys::KeyboardEvent) -> bool {
        ev.key() == nativeview_abi::CLOSE_KEY_ESCAPE
            && !ev.default_prevented()
            && !ev.is_composing()
            && !ev.repeat()
            && !(ev.ctrl_key() || ev.meta_key() || ev.alt_key())
    }

    /// A close request this module routed to an open overlay it watches ([`crate::close_watch`]).
    /// Its watcher is spent: a new one is armed after the app ran, if the app keeps it open.
    pub(crate) fn close_requested(_ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        let watched = TOP_LAYER.with(|cell| {
            let mut tl = cell.borrow_mut();
            let o = tl.open.iter_mut().find(|o| &o.el == el)?;
            (o.mode.close == CloseOwner::Emulated && is_open(el)).then(|| o.watcher = None)
        });
        watched?;
        rearm_after_app();
        Some(BridgedEvent::from(CLOSE_EVENT))
    }

    /// Re-plans close requests in a later task, after the app handled the reported `close`.
    fn rearm_after_app() {
        let cb = Closure::once_into_js(|| TOP_LAYER.with(|cell| sync_close_requests(&mut cell.borrow_mut())));
        if let Some(win) = web_sys::window() {
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 0);
        }
    }


    /// Re-plans close requests over the open overlays ([`ClosePlan`]): arms a `CloseWatcher` for
    /// every reachable emulated overlay that has none (in show order), drops the others, and
    /// attaches the `keydown` listener only while the plan needs it.
    pub(crate) fn sync_close_requests(tl: &mut TopLayer) {
        let cw = web_caps().has(WebCap::CloseWatcher);
        let owners = close_owners(&tl.open);
        let plan = ClosePlan::new(&owners, cw);
        for (i, (o, &owner)) in tl.open.iter_mut().zip(&owners).enumerate() {
            if !plan.watches(i, owner, cw) {
                o.watcher = None;
            } else if o.watcher.is_none() {
                o.watcher = Some(create_watcher(&o.el));
            }
        }
        if plan.listen != tl.key_listener.is_some() {
            tl.key_listener = plan.listen.then(|| KeyListener::attach(on_close_keydown)).flatten();
        }
    }

    /// Owners in show order; an overlay the browser already closed owns nothing.
    fn close_owners(open: &[OpenOverlay]) -> Vec<CloseOwner> {
        open.iter()
            .map(|o| if is_open(&o.el) { o.mode.close } else { CloseOwner::Ignore })
            .collect()
    }

    /// `window` `keydown` (after the document's key dispatcher): the HTML close request steps for
    /// an `Escape` nobody `preventDefault()`ed, where the browser has no `CloseWatcher` for it.
    fn on_close_keydown(ev: web_sys::KeyboardEvent) {
        if !is_close_request_keydown(&ev) {
            return;
        }
        let cw = web_caps().has(WebCap::CloseWatcher);
        let target = TOP_LAYER.with(|cell| {
            let tl = cell.borrow();
            match ClosePlan::new(&close_owners(&tl.open), cw).key {
                KeyOwner::Pass => None,
                KeyOwner::Swallow => Some(None),
                KeyOwner::Close(i) => Some(Some(tl.open[i].el.clone())),
            }
        });
        let Some(target) = target else {
            return;
        };
        ev.prevent_default();
        // Outside the borrow: the bridge re-enters the top layer.
        if let Some(el) = target {
            request_close(&el);
        }
    }

    /// The `window` `keydown` listener; removed on drop.
    pub(crate) struct KeyListener(Closure<dyn Fn(web_sys::KeyboardEvent)>);

    impl KeyListener {
        pub(crate) fn attach(f: fn(web_sys::KeyboardEvent)) -> Option<Self> {
            let win = web_sys::window()?;
            let cb = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(f);
            win.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok()?;
            Some(Self(cb))
        }
    }

    impl Drop for KeyListener {
        fn drop(&mut self) {
            if let Some(win) = web_sys::window() {
                let _ = win.remove_event_listener_with_callback("keydown", self.0.as_ref().unchecked_ref());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CloseOwner::{Blocks, Emulated, Ignore, Native};
    use super::*;

    const ALL: WebCaps = WebCaps::NONE
        .with(WebCap::CloseWatcher)
        .with(WebCap::DialogClosedBy)
        .with(WebCap::PopoverHint)
        .with(WebCap::Popover);

    #[test]
    fn owner_follows_what_the_browser_watches() {
        use TopLayerKind::{Dialog, Plain, Popover};
        let none = WebCaps::NONE;
        // Escapable.
        assert_eq!(close_owner(Dialog, true, true, none), Native, "showModal() always has a watcher");
        assert_eq!(close_owner(Dialog, true, false, ALL), Native, "closedby on show()");
        assert_eq!(close_owner(Dialog, true, false, none), Emulated, "show() without closedBy");
        assert_eq!(close_owner(Popover(PopoverMode::Auto), true, false, none), Native);
        assert_eq!(close_owner(Popover(PopoverMode::Hint), true, false, ALL), Native);
        assert_eq!(close_owner(Popover(PopoverMode::Hint), true, false, none), Emulated);
        assert_eq!(close_owner(Popover(PopoverMode::Manual), true, false, ALL), Emulated);
        assert_eq!(close_owner(Plain, true, false, ALL), Emulated);
        assert_eq!(close_owner(Plain, true, true, ALL), Emulated);
        // Non-escapable: modals swallow, everything else is passed.
        for kind in [Dialog, Plain, Popover(PopoverMode::Manual), Popover(PopoverMode::Auto)] {
            assert_eq!(close_owner(kind, false, true, ALL), Blocks);
            assert_eq!(close_owner(kind, false, false, ALL), Ignore);
            assert_eq!(close_owner(kind, false, false, none), Ignore);
        }
    }

    #[test]
    fn hint_is_written_manual_only_where_unsupported() {
        let hint = WebCaps::NONE.with(WebCap::PopoverHint);
        assert_eq!(live_popover_mode(PopoverMode::Hint, hint), PopoverMode::Hint);
        assert_eq!(live_popover_mode(PopoverMode::Hint, WebCaps::NONE), PopoverMode::Manual);
        for caps in [hint, WebCaps::NONE] {
            assert_eq!(live_popover_mode(PopoverMode::Auto, caps), PopoverMode::Auto);
            assert_eq!(live_popover_mode(PopoverMode::Manual, caps), PopoverMode::Manual);
        }
    }

    #[test]
    fn empty_and_passive_stacks_need_nothing() {
        for cw in [true, false] {
            let plan = ClosePlan::new(&[], cw);
            assert_eq!(plan, ClosePlan { reachable_from: 0, key: KeyOwner::Pass, listen: false });
            let plan = ClosePlan::new(&[Ignore, Native, Ignore], cw);
            assert_eq!(plan, ClosePlan { reachable_from: 0, key: KeyOwner::Pass, listen: false });
        }
    }

    #[test]
    fn topmost_owner_answers_escape_and_ignored_overlays_are_passed() {
        // Emulated below a native popover: the native one is topmost.
        let plan = ClosePlan::new(&[Emulated, Native], false);
        assert_eq!(plan.key, KeyOwner::Pass);
        assert!(plan.listen);
        // Emulated topmost, a non-escapable popover above it is passed.
        let plan = ClosePlan::new(&[Native, Emulated, Ignore], false);
        assert_eq!(plan.key, KeyOwner::Close(1));
        // With CloseWatcher the browser routes it: no listener, watchers instead.
        let plan = ClosePlan::new(&[Native, Emulated, Ignore], true);
        assert_eq!(plan.key, KeyOwner::Pass);
        assert!(!plan.listen);
        assert!(plan.watches(1, Emulated, true));
        assert!(!plan.watches(0, Native, true));
        assert!(!plan.watches(1, Emulated, false), "no watcher without CloseWatcher");
    }

    #[test]
    fn non_escapable_modal_swallows_and_unwatches_everything_beneath() {
        let owners = [Emulated, Native, Blocks, Ignore];
        for cw in [true, false] {
            let plan = ClosePlan::new(&owners, cw);
            assert_eq!(plan.reachable_from, 3);
            assert_eq!(plan.key, KeyOwner::Swallow);
            assert!(plan.listen, "Escape must be preventDefault()ed");
            assert!(!plan.watches(0, Emulated, cw));
        }
        // An escapable overlay opened above the blocking modal is reachable again.
        let owners = [Emulated, Blocks, Emulated];
        let plan = ClosePlan::new(&owners, true);
        assert_eq!(plan.reachable_from, 2);
        assert!(!plan.watches(0, Emulated, true));
        assert!(plan.watches(2, Emulated, true));
        assert_eq!(ClosePlan::new(&owners, false).key, KeyOwner::Close(2));
        // Two blocking modals: the topmost one decides.
        let plan = ClosePlan::new(&[Blocks, Emulated, Blocks], false);
        assert_eq!(plan.reachable_from, 3);
        assert_eq!(plan.key, KeyOwner::Swallow);
    }

    #[test]
    fn nested_emulated_overlays_close_topmost_first() {
        let mut owners = vec![Emulated, Emulated, Emulated];
        let mut closed = Vec::new();
        while let KeyOwner::Close(i) = ClosePlan::new(&owners, false).key {
            closed.push(i);
            owners.truncate(i);
        }
        assert_eq!(closed, [2, 1, 0]);
        assert!(!ClosePlan::new(&owners, false).listen);
    }
}
