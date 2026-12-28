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
//! - Elsewhere (including Chrome 120–125 without `CloseWatcher`) one `window` `keydown` listener
//!   (bubble phase, after the document's key dispatcher) runs the HTML close request steps for
//!   `Escape`, and [`crate::history_guard`] pushes one sentinel `history` entry so Android Back
//!   (`popstate`) dismisses the topmost open overlay instead of leaving the page.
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

/// What an Android Back (`popstate`) does when `window.CloseWatcher` is absent (Chrome 120–125).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackOwner {
    /// No open overlay claims Back.
    Pass,
    /// Dismiss the overlay at this show-order index (native or emulated).
    Close(usize),
    /// A non-escapable modal swallows Back (re-arms sentinel, stays open).
    Swallow,
}

/// Close-request routing over the open overlays' owners in show order (last = topmost).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClosePlan {
    /// Overlays below this index sit beneath a non-escapable modal: they own no watcher.
    pub(crate) reachable_from: usize,
    /// The topmost overlay that owns `Escape` keydown handling.
    pub(crate) key: KeyOwner,
    /// The topmost overlay that owns Android Back (`popstate`) when `CloseWatcher` is absent.
    pub(crate) back: BackOwner,
    /// Whether the `keydown` listener must exist.
    pub(crate) listen: bool,
    /// Whether the Chrome 120–125 sentinel history guard must stay active.
    pub(crate) history_guard: bool,
}

impl ClosePlan {
    /// Plans `owners` (show order) for a browser with or without `CloseWatcher` and optional
    /// Android-Back history fallback (`history_fallback` is only true when `!close_watcher` and
    /// the browser relies on history back).
    pub(crate) fn new(owners: &[CloseOwner], close_watcher: bool, history_fallback: bool) -> Self {
        let reachable_from = owners
            .iter()
            .rposition(|&o| o == CloseOwner::Blocks)
            .map_or(0, |i| i + 1);
        let topmost = owners.iter().enumerate().rev().find(|&(_, &o)| o != CloseOwner::Ignore);
        let key = match topmost {
            Some((_, CloseOwner::Blocks)) => KeyOwner::Swallow,
            Some((i, CloseOwner::Emulated)) if !close_watcher => KeyOwner::Close(i),
            _ => KeyOwner::Pass,
        };
        let use_history = !close_watcher && history_fallback;
        let back = if !use_history {
            BackOwner::Pass
        } else {
            match topmost {
                Some((_, CloseOwner::Blocks)) => BackOwner::Swallow,
                Some((i, CloseOwner::Native | CloseOwner::Emulated)) => BackOwner::Close(i),
                _ => BackOwner::Pass,
            }
        };
        let listen = owners.iter().enumerate().any(|(i, &o)| {
            o == CloseOwner::Blocks || (!close_watcher && o == CloseOwner::Emulated && i >= reachable_from)
        });
        let history_guard = use_history && topmost.is_some();
        Self { reachable_from, key, back, listen, history_guard }
    }

    /// Whether the overlay at `index` with `owner` owns a `CloseWatcher`.
    pub(crate) fn watches(&self, index: usize, owner: CloseOwner, close_watcher: bool) -> bool {
        close_watcher && owner == CloseOwner::Emulated && index >= self.reachable_from
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::{
    CLOSE_REQUEST_EVENT, KeyListener, Watcher, close_requested, execute_history_action,
    request_close, sync_close_requests,
};

#[cfg(target_arch = "wasm32")]
mod live {
    use nativeview_backend_web::{BridgedEvent, WebCap, web_caps};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use std::cell::Cell;

    use super::{BackOwner, CloseOwner, ClosePlan, KeyOwner};
    use crate::history_guard::{
        HistoryAction, PopAction, apply_history_action, current_state_token,
        needs_history_back_guard,
    };
    use crate::overlay::{CLOSE_EVENT, close_overlay_element, is_open};
    use crate::top_layer::{OpenOverlay, TOP_LAYER, TopLayer};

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
export function nv_defer_after_frame(cb) {
  if (typeof window.requestAnimationFrame === 'function') {
    window.requestAnimationFrame(() => window.setTimeout(cb, 0));
  } else {
    window.setTimeout(cb, 0);
  }
}
")]
    extern "C" {
        fn nv_close_watcher(el: &web_sys::Element) -> wasm_bindgen::JsValue;
        fn nv_close_watcher_destroy(w: &wasm_bindgen::JsValue);
        fn nv_defer_after_frame(cb: &wasm_bindgen::JsValue);
    }

    thread_local! {
        static REARM_PENDING: Cell<bool> = const { Cell::new(false) };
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

    /// A close request this module routed to an open overlay it watches ([`crate::close_watch`]),
    /// or an emulated light-dismiss on a plain overlay without native `[popover]` support.
    /// Its watcher is spent: a new one is armed after the app ran, if the app keeps it open.
    pub(crate) fn close_requested(_ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
        let rearm = TOP_LAYER.with(|cell| {
            let mut tl = cell.borrow_mut();
            let o = tl.open.iter_mut().find(|o| &o.el == el)?;
            if !is_open(el) {
                if o.mode.plain && o.mode.emulated && !o.reported {
                    o.reported = true;
                    return Some(false);
                }
                return None;
            }
            if o.mode.close == CloseOwner::Emulated {
                o.watcher = None;
                Some(true)
            } else if o.mode.plain && o.mode.emulated {
                Some(false)
            } else {
                None
            }
        })?;
        if rearm {
            rearm_after_app();
        }
        Some(BridgedEvent::from(CLOSE_EVENT))
    }

    /// Re-plans close requests after the next animation frame (coalesced), once the app has
    /// drained the reported `close` and reconciled the DOM.
    fn rearm_after_app() {
        if REARM_PENDING.replace(true) {
            return;
        }
        let cb = Closure::once_into_js(|| {
            REARM_PENDING.set(false);
            let action = TOP_LAYER.with(|cell| sync_close_requests(&mut cell.borrow_mut()));
            execute_history_action(action);
        });
        nv_defer_after_frame(&cb);
    }

    /// Runs a pending [`HistoryAction`] outside any `TOP_LAYER` borrow and rolls back guard state
    /// if the browser rejected `pushState` / `back`.
    pub(crate) fn execute_history_action(action: HistoryAction) {
        if action == HistoryAction::None {
            return;
        }
        if !apply_history_action(action) {
            TOP_LAYER.with(|cell| {
                let mut tl = cell.borrow_mut();
                match action {
                    HistoryAction::PushSentinel(_) => tl.history_guard.state.on_push_failed(),
                    HistoryAction::PopSentinel => tl.history_guard.state.on_pop_failed(),
                    HistoryAction::None => {}
                }
                tl.history_guard.sync_listener(on_close_popstate);
            });
        }
    }

    /// Re-plans close requests over the open overlays ([`ClosePlan`]): arms a `CloseWatcher` for
    /// every reachable emulated overlay that has none (in show order), drops the others, attaches
    /// the `keydown` listener only while the plan needs it, and returns any history guard action
    /// to execute after releasing the `TOP_LAYER` borrow.
    pub(crate) fn sync_close_requests(tl: &mut TopLayer) -> HistoryAction {
        let cw = web_caps().has(WebCap::CloseWatcher);
        let hf = !cw && needs_history_back_guard();
        let owners = close_owners(&tl.open);
        let plan = ClosePlan::new(&owners, cw, hf);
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
        tl.history_guard.sync(plan.history_guard, on_close_popstate)
    }

    /// `window` `popstate` fallback for Chrome 120–125 Android without `CloseWatcher`: Android Back
    /// pops our single sentinel entry instead of leaving the page, dismissing the topmost overlay.
    fn on_close_popstate(_ev: web_sys::Event) {
        let tok = current_state_token();
        let cw = web_caps().has(WebCap::CloseWatcher);
        let hf = !cw && needs_history_back_guard();
        enum Next {
            None,
            Repush(u32),
            Swallow,
            Dismiss { el: web_sys::Element, native_close: bool },
        }
        let next = TOP_LAYER.with(|cell| {
            let mut tl = cell.borrow_mut();
            let matches = tl.history_guard.state.active_token().is_some_and(|t| t == tok);
            let outcome = match tl.history_guard.state.on_popstate(matches) {
                PopAction::Ignore => Next::None,
                PopAction::RepushSentinel(t) => Next::Repush(t),
                PopAction::DismissTopmost => {
                    match ClosePlan::new(&close_owners(&tl.open), cw, hf).back {
                        BackOwner::Pass => Next::None,
                        BackOwner::Swallow => Next::Swallow,
                        BackOwner::Close(i) => {
                            let o = &tl.open[i];
                            Next::Dismiss {
                                el: o.el.clone(),
                                native_close: o.mode.close == CloseOwner::Native,
                            }
                        }
                    }
                }
            };
            tl.history_guard.sync_listener(on_close_popstate);
            outcome
        });
        match next {
            Next::None => {}
            Next::Repush(t) => execute_history_action(HistoryAction::PushSentinel(t)),
            Next::Swallow => {
                let action = TOP_LAYER.with(|cell| sync_close_requests(&mut cell.borrow_mut()));
                execute_history_action(action);
            }
            Next::Dismiss { el, native_close } => {
                if native_close {
                    close_overlay_element(&el);
                    rearm_after_app();
                } else {
                    // `close_requested` already schedules the coalesced post-frame rearm.
                    request_close(&el);
                }
            }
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
            match ClosePlan::new(&close_owners(&tl.open), cw, false).key {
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
        for (cw, hf) in [(true, false), (false, false), (false, true)] {
            let plan = ClosePlan::new(&[], cw, hf);
            assert_eq!(
                plan,
                ClosePlan {
                    reachable_from: 0,
                    key: KeyOwner::Pass,
                    back: BackOwner::Pass,
                    listen: false,
                    history_guard: false,
                }
            );
            let plan = ClosePlan::new(&[Ignore, Ignore], cw, hf);
            assert_eq!(
                plan,
                ClosePlan {
                    reachable_from: 0,
                    key: KeyOwner::Pass,
                    back: BackOwner::Pass,
                    listen: false,
                    history_guard: false,
                }
            );
        }
        // Desktop browser without CloseWatcher (`hf = false`) must never arm history guard.
        let desktop_no_cw = ClosePlan::new(&[Ignore, Native, Ignore], false, false);
        assert_eq!(desktop_no_cw.back, BackOwner::Pass);
        assert!(!desktop_no_cw.history_guard);
        assert!(!desktop_no_cw.listen);
        // Android browser without CloseWatcher (`hf = true`) arms history guard for Android Back.
        let android_no_cw = ClosePlan::new(&[Ignore, Native, Ignore], false, true);
        assert_eq!(android_no_cw.key, KeyOwner::Pass);
        assert_eq!(android_no_cw.back, BackOwner::Close(1));
        assert!(android_no_cw.history_guard);
        assert!(!android_no_cw.listen);
    }

    #[test]
    fn topmost_owner_answers_escape_and_ignored_overlays_are_passed() {
        // Emulated below a native popover: the native one is topmost.
        let plan = ClosePlan::new(&[Emulated, Native], false, true);
        assert_eq!(plan.key, KeyOwner::Pass);
        assert_eq!(plan.back, BackOwner::Close(1));
        assert!(plan.listen);
        assert!(plan.history_guard);
        // Emulated topmost, a non-escapable popover above it is passed.
        let plan = ClosePlan::new(&[Native, Emulated, Ignore], false, true);
        assert_eq!(plan.key, KeyOwner::Close(1));
        assert_eq!(plan.back, BackOwner::Close(1));
        assert!(plan.history_guard);
        // Desktop without CloseWatcher (`hf = false`): Escape listener yes, history guard no.
        let desktop = ClosePlan::new(&[Native, Emulated, Ignore], false, false);
        assert_eq!(desktop.key, KeyOwner::Close(1));
        assert_eq!(desktop.back, BackOwner::Pass);
        assert!(desktop.listen);
        assert!(!desktop.history_guard);
        // With CloseWatcher the browser routes it: no listener, no history guard, watchers instead.
        let plan = ClosePlan::new(&[Native, Emulated, Ignore], true, true);
        assert_eq!(plan.key, KeyOwner::Pass);
        assert_eq!(plan.back, BackOwner::Pass);
        assert!(!plan.listen);
        assert!(!plan.history_guard);
        assert!(plan.watches(1, Emulated, true));
        assert!(!plan.watches(0, Native, true));
        assert!(!plan.watches(1, Emulated, false), "no watcher without CloseWatcher");
    }

    #[test]
    fn non_escapable_modal_swallows_and_unwatches_everything_beneath() {
        let owners = [Emulated, Native, Blocks, Ignore];
        for (cw, hf) in [(true, true), (false, false), (false, true)] {
            let plan = ClosePlan::new(&owners, cw, hf);
            assert_eq!(plan.reachable_from, 3);
            assert_eq!(plan.key, KeyOwner::Swallow);
            assert_eq!(plan.back, if !cw && hf { BackOwner::Swallow } else { BackOwner::Pass });
            assert_eq!(plan.history_guard, !cw && hf);
            assert!(plan.listen, "Escape must be preventDefault()ed");
            assert!(!plan.watches(0, Emulated, cw));
        }
        let owners = [Emulated, Blocks, Emulated];
        let plan = ClosePlan::new(&owners, true, true);
        assert_eq!(plan.reachable_from, 2);
        assert!(!plan.watches(0, Emulated, true));
        assert!(plan.watches(2, Emulated, true));
        assert_eq!(ClosePlan::new(&owners, false, true).key, KeyOwner::Close(2));
        assert_eq!(ClosePlan::new(&owners, false, true).back, BackOwner::Close(2));
        let plan = ClosePlan::new(&[Blocks, Emulated, Blocks], false, true);
        assert_eq!(plan.reachable_from, 3);
        assert_eq!(plan.key, KeyOwner::Swallow);
        assert_eq!(plan.back, BackOwner::Swallow);
    }

    #[test]
    fn nested_emulated_overlays_close_topmost_first() {
        let mut owners = vec![Emulated, Emulated, Emulated];
        let mut closed = Vec::new();
        while let KeyOwner::Close(i) = ClosePlan::new(&owners, false, false).key {
            closed.push(i);
            owners.truncate(i);
        }
        assert_eq!(closed, [2, 1, 0]);
        assert!(!ClosePlan::new(&owners, false, false).listen);
    }
}
