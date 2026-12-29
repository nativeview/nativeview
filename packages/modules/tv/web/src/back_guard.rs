//! Chrome 120–125 Android Back fallback when `window.CloseWatcher` is absent: maintains at most
//! one sentinel `window.history` entry while an open overlay claims Back (and `nativeview-web-html`
//! has not already armed its own `__nvCloseGuard`), observes DOM overlay lifecycle mutations via a
//! lightweight coalesced `MutationObserver`, intercepts `popstate` to dismiss the topmost overlay
//! via the TV controller's close-request path instead of exiting the page, and cleans up the
//! sentinel when overlays close or the controller uninstalls.

/// Action returned by [`BackHistoryGuardState::sync`] for the browser `window.history` bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackGuardAction {
    /// Leave `window.history` untouched.
    None,
    /// Push `{ ...curPlainState, __nvTvBackGuard: token }` with an unchanged URL.
    PushSentinel(u32),
    /// Pop the active sentinel entry (`history.back()`).
    PopSentinel,
}

/// Outcome returned by [`BackHistoryGuardState::on_popstate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackPopOutcome {
    /// Ignore (programmatic cleanup pop, Forward onto sentinel, or unrelated history navigation).
    Ignore,
    /// Programmatic cleanup settled while overlays reopened: re-push a fresh sentinel.
    RepushSentinel(u32),
    /// User Android Back gesture popped our sentinel: dismiss the topmost open overlay.
    HandleBack,
}

/// Returns `true` when `user_agent` identifies an Android browser/WebView whose hardware/gesture
/// Back navigates history when `window.CloseWatcher` is absent (e.g. Chrome 120–125 on Android /
/// Android TV WebView). Desktop browsers do not bind Back to CloseWatcher and must not push
/// history entries (which would destroy the user's forward history stack).
#[inline]
pub fn ua_needs_back_history_guard(user_agent: &str) -> bool {
    user_agent
        .as_bytes()
        .windows(7)
        .any(|w| w.eq_ignore_ascii_case(b"android"))
}

/// Pure eligibility gate for arming the `tv-web` history sentinel: only on Android browsers
/// lacking `CloseWatcher`, while an overlay claims Back, and only when `nativeview-web-html-web`
/// has not already armed its own `__nvCloseGuard` sentinel (preventing duplicate history entries).
#[inline]
pub const fn should_arm_back_guard(
    has_close_watcher: bool,
    android_ua: bool,
    has_open_overlay: bool,
    web_html_guard_active: bool,
) -> bool {
    !has_close_watcher && android_ua && has_open_overlay && !web_html_guard_active
}

/// Pure state machine tracking our single sentinel `window.history` entry.
#[derive(Debug, Default)]
pub struct BackHistoryGuardState {
    sentinel_active: bool,
    pending_cleanup_pops: u32,
    want_active: bool,
    /// Set when the app calls `history.pushState`/`replaceState` while an overlay stays open, or
    /// when `pushState` fails (sandboxed iframe), so we never stack orphaned sentinels. Cleared
    /// once `!want_active`.
    relinquished: bool,
    uninstalled: bool,
    next_token: u32,
    active_token: Option<u32>,
}

impl BackHistoryGuardState {
    /// Currently active sentinel token, if one is pushed.
    #[inline]
    pub const fn active_token(&self) -> Option<u32> {
        self.active_token
    }

    /// Whether the guard has been permanently uninstalled.
    #[inline]
    pub const fn is_uninstalled(&self) -> bool {
        self.uninstalled
    }

    /// Whether a DOM overlay observer should be attached for this environment.
    #[inline]
    pub const fn should_attach_observer(&self, has_close_watcher: bool, android_ua: bool) -> bool {
        !self.uninstalled && !has_close_watcher && android_ua
    }

    /// Whether a `popstate` listener must stay attached (only while a sentinel is active or a
    /// programmatic cleanup pop is in flight).
    #[inline]
    pub const fn needs_listener(&self) -> bool {
        !self.uninstalled && (self.sentinel_active || self.pending_cleanup_pops > 0)
    }

    fn alloc_token(&mut self) -> u32 {
        let mut next = self.next_token.wrapping_add(1);
        if next == 0 {
            next = 1;
        }
        self.next_token = next;
        next
    }

    /// Reconciles guard state with `want_active`, `state_matches_active`
    /// (`history.state.__nvTvBackGuard == active_token`), and `web_html_guard_active`
    /// (`history.state.__nvCloseGuard != 0`).
    ///
    /// When `web_html_guard_active` is `true`, the current history entry is owned by
    /// `nativeview-web-html-web` (even if its `Object.assign` copied `__nvTvBackGuard` onto it):
    /// `tv-web` relinquishes without EVER emitting [`BackGuardAction::PopSentinel`].
    pub fn sync(
        &mut self,
        want_active: bool,
        state_matches_active: bool,
        web_html_guard_active: bool,
    ) -> BackGuardAction {
        if self.uninstalled {
            return BackGuardAction::None;
        }
        if web_html_guard_active {
            self.want_active = false;
            self.sentinel_active = false;
            self.active_token = None;
            self.relinquished = false;
            return BackGuardAction::None;
        }
        self.want_active = want_active;
        if want_active {
            if self.sentinel_active {
                if state_matches_active {
                    return BackGuardAction::None;
                }
                // App navigated history while the overlay stayed open: relinquish guard cleanly.
                self.sentinel_active = false;
                self.active_token = None;
                self.relinquished = true;
                return BackGuardAction::None;
            }
            if self.relinquished || self.pending_cleanup_pops > 0 {
                return BackGuardAction::None;
            }
            let tok = self.alloc_token();
            self.sentinel_active = true;
            self.active_token = Some(tok);
            BackGuardAction::PushSentinel(tok)
        } else {
            self.relinquished = false;
            if self.sentinel_active {
                self.sentinel_active = false;
                self.active_token = None;
                if state_matches_active {
                    self.pending_cleanup_pops = self.pending_cleanup_pops.saturating_add(1);
                    BackGuardAction::PopSentinel
                } else {
                    BackGuardAction::None
                }
            } else {
                BackGuardAction::None
            }
        }
    }

    /// Clears sentinel state when `history.pushState` fails (e.g. opaque origin / sandboxed iframe).
    pub fn on_push_failed(&mut self) {
        self.sentinel_active = false;
        self.active_token = None;
        self.relinquished = true;
    }

    /// Clears a pending cleanup pop when `history.back()` fails synchronously.
    pub fn on_pop_failed(&mut self) {
        self.pending_cleanup_pops = self.pending_cleanup_pops.saturating_sub(1);
    }

    /// Permanently tears down the guard, emitting a cleanup pop if our sentinel still owns the
    /// current entry and ensuring subsequent `sync` / `on_popstate` calls are no-ops.
    pub fn uninstall(
        &mut self,
        state_matches_active: bool,
        web_html_guard_active: bool,
    ) -> BackGuardAction {
        if self.uninstalled {
            return BackGuardAction::None;
        }
        let action = self.sync(false, state_matches_active, web_html_guard_active);
        self.uninstalled = true;
        action
    }

    /// Processes a `window` `popstate` event given `state_matches_active`.
    pub fn on_popstate(&mut self, state_matches_active: bool) -> BackPopOutcome {
        if self.uninstalled {
            return BackPopOutcome::Ignore;
        }
        if self.pending_cleanup_pops > 0 {
            self.pending_cleanup_pops -= 1;
            if self.pending_cleanup_pops == 0
                && self.want_active
                && !self.sentinel_active
                && !self.relinquished
            {
                let tok = self.alloc_token();
                self.sentinel_active = true;
                self.active_token = Some(tok);
                return BackPopOutcome::RepushSentinel(tok);
            }
            return BackPopOutcome::Ignore;
        }
        if !self.sentinel_active || state_matches_active {
            return BackPopOutcome::Ignore;
        }
        self.sentinel_active = false;
        self.active_token = None;
        BackPopOutcome::HandleBack
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::BackHistoryGuard;

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::Cell;
    use std::rc::Weak;

    use nativeview_backend_web::{WebCap, web_caps};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;
    use wasm_bindgen::{JsCast, JsValue};

    use super::{
        BackGuardAction, BackHistoryGuardState, BackPopOutcome, should_arm_back_guard,
        ua_needs_back_history_guard,
    };
    use crate::Inner;

    #[wasm_bindgen(inline_js = "
export function nv_tv_web_html_guard_active() {
  try {
    const s = window.history.state;
    return !!(s && typeof s === 'object' && typeof s.__nvCloseGuard === 'number' && s.__nvCloseGuard !== 0);
  } catch (_) { return false; }
}
export function nv_tv_history_push_guard(token) {
  try {
    if (nv_tv_web_html_guard_active()) return false;
    const cur = window.history.state;
    if (cur && typeof cur === 'object' && !Array.isArray(cur) && Object.getPrototypeOf(cur) === Object.prototype) {
      try {
        const next = Object.assign({}, cur, { __nvTvBackGuard: token });
        delete next.__nvCloseGuard;
        window.history.pushState(next, '');
        return true;
      } catch (_) {}
    }
    window.history.pushState({ __nvTvBackGuard: token }, '');
    return true;
  } catch (_) { return false; }
}
export function nv_tv_history_pop_guard() {
  try {
    if (nv_tv_web_html_guard_active()) return false;
    window.history.back();
    return true;
  } catch (_) { return false; }
}
export function nv_tv_history_state_token() {
  try {
    const s = window.history.state;
    if (!s || typeof s !== 'object') return 0;
    if (typeof s.__nvCloseGuard === 'number' && s.__nvCloseGuard !== 0) return 0;
    return typeof s.__nvTvBackGuard === 'number' ? (s.__nvTvBackGuard >>> 0) : 0;
  } catch (_) { return 0; }
}
export function nv_tv_navigator_user_agent() {
  try {
    const nav = window.navigator;
    if (nav && nav.userAgentData && typeof nav.userAgentData.platform === 'string' && nav.userAgentData.platform.toLowerCase() === 'android') return 'Android';
    return (nav && typeof nav.userAgent === 'string') ? nav.userAgent : '';
  } catch (_) { return ''; }
}
export function nv_tv_observe_overlays(cb) {
  try {
    const root = document.documentElement;
    if (!root || typeof MutationObserver !== 'function') return null;
    let scheduled = false, disposed = false, timerId = null;
    const flush = () => { scheduled = false; timerId = null; if (!disposed) cb(); };
    const schedule = () => {
      if (disposed || scheduled) return;
      scheduled = true;
      if (typeof queueMicrotask === 'function') queueMicrotask(flush);
      else timerId = window.setTimeout(flush, 0);
    };
    const obs = new MutationObserver(schedule);
    obs.observe(root, {
      childList: true, subtree: true, attributes: true,
      attributeFilter: [
        'open', 'popover', 'aria-modal', 'aria-hidden', 'data-nv-overlay',
        'data-nv-overlay-close', 'closedby', 'style', 'class', 'hidden', 'inert'
      ]
    });
    return {
      obs,
      dispose() {
        disposed = true;
        if (timerId !== null) { window.clearTimeout(timerId); timerId = null; }
        obs.disconnect();
      }
    };
  } catch (_) { return null; }
}
export function nv_tv_disconnect_observer(handle) {
  try { if (handle && typeof handle.dispose === 'function') handle.dispose(); } catch (_) {}
}
export function nv_tv_defer_after_frame(cb) {
  if (typeof window.requestAnimationFrame === 'function') window.requestAnimationFrame(() => window.setTimeout(cb, 0));
  else window.setTimeout(cb, 0);
}
")]
    extern "C" {
        fn nv_tv_history_push_guard(token: u32) -> bool;
        fn nv_tv_history_pop_guard() -> bool;
        fn nv_tv_history_state_token() -> u32;
        fn nv_tv_web_html_guard_active() -> bool;
        fn nv_tv_navigator_user_agent() -> String;
        fn nv_tv_observe_overlays(cb: &JsValue) -> JsValue;
        fn nv_tv_disconnect_observer(obs: &JsValue);
        fn nv_tv_defer_after_frame(cb: &JsValue);
    }

    struct PopStateListener(Closure<dyn FnMut(web_sys::Event)>);

    impl PopStateListener {
        fn attach(controller: Weak<Inner>) -> Option<Self> {
            let win = web_sys::window()?;
            let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                if let Some(ctrl) = controller.upgrade() {
                    ctrl.handle_back_guard_popstate();
                }
            });
            win.add_event_listener_with_callback("popstate", cb.as_ref().unchecked_ref())
                .ok()?;
            Some(Self(cb))
        }
    }

    impl Drop for PopStateListener {
        fn drop(&mut self) {
            if let Some(win) = web_sys::window() {
                let _ = win.remove_event_listener_with_callback(
                    "popstate",
                    self.0.as_ref().unchecked_ref(),
                );
            }
        }
    }

    struct OverlayObserver {
        handle: JsValue,
        _cb: Closure<dyn FnMut()>,
    }

    impl OverlayObserver {
        fn attach(controller: Weak<Inner>) -> Option<Self> {
            let cb = Closure::<dyn FnMut()>::new(move || {
                if let Some(ctrl) = controller.upgrade() {
                    ctrl.sync_back_history_guard();
                }
            });
            let handle = nv_tv_observe_overlays(cb.as_ref());
            if handle.is_null() || handle.is_undefined() {
                return None;
            }
            Some(Self { handle, _cb: cb })
        }
    }

    impl Drop for OverlayObserver {
        fn drop(&mut self) {
            nv_tv_disconnect_observer(&self.handle);
        }
    }

    /// Live `wasm32` history guard pairing [`BackHistoryGuardState`] with a lazy `popstate`
    /// listener and coalesced `MutationObserver` bound to the owning [`Inner`] controller.
    #[derive(Default)]
    pub(crate) struct BackHistoryGuard {
        state: BackHistoryGuardState,
        listener: Option<PopStateListener>,
        observer: Option<OverlayObserver>,
        rearm_pending: Cell<bool>,
        uninstalled: bool,
    }

    impl BackHistoryGuard {
        #[inline]
        fn state_matches_active(&self) -> bool {
            let tok = nv_tv_history_state_token();
            self.state.active_token().is_some_and(|t| t == tok)
        }

        pub(crate) fn plan_sync(
            &mut self,
            controller: &Weak<Inner>,
            has_open_overlay: bool,
        ) -> BackGuardAction {
            if self.uninstalled {
                return BackGuardAction::None;
            }
            let has_cw = web_caps().has(WebCap::CloseWatcher);
            let android = ua_needs_back_history_guard(&nv_tv_navigator_user_agent());
            if self.state.should_attach_observer(has_cw, android) && self.observer.is_none() {
                self.observer = OverlayObserver::attach(Weak::clone(controller));
            }
            let web_html_active = nv_tv_web_html_guard_active();
            let want = should_arm_back_guard(has_cw, android, has_open_overlay, web_html_active);
            let matches = self.state_matches_active();
            let action = self.state.sync(want, matches, web_html_active);
            self.sync_listener(controller);
            action
        }

        pub(crate) fn plan_uninstall(&mut self) -> BackGuardAction {
            self.uninstalled = true;
            let matches = self.state_matches_active();
            let action = self.state.uninstall(matches, nv_tv_web_html_guard_active());
            self.listener = None;
            self.observer = None;
            self.rearm_pending.set(false);
            action
        }

        pub(crate) fn on_popstate(&mut self, controller: &Weak<Inner>) -> BackPopOutcome {
            if self.uninstalled {
                return BackPopOutcome::Ignore;
            }
            let outcome = self.state.on_popstate(self.state_matches_active());
            self.sync_listener(controller);
            outcome
        }

        pub(crate) fn on_action_failed(&mut self, action: BackGuardAction, controller: &Weak<Inner>) {
            match action {
                BackGuardAction::PushSentinel(_) => self.state.on_push_failed(),
                BackGuardAction::PopSentinel => self.state.on_pop_failed(),
                BackGuardAction::None => {}
            }
            self.sync_listener(controller);
        }

        pub(crate) fn apply_action(action: BackGuardAction) -> bool {
            match action {
                BackGuardAction::None => true,
                BackGuardAction::PushSentinel(tok) => nv_tv_history_push_guard(tok),
                BackGuardAction::PopSentinel => nv_tv_history_pop_guard(),
            }
        }

        fn sync_listener(&mut self, controller: &Weak<Inner>) {
            let want = self.state.needs_listener();
            if want != self.listener.is_some() {
                self.listener = want.then(|| PopStateListener::attach(Weak::clone(controller))).flatten();
            }
        }
    }

    impl Inner {
        pub(crate) fn sync_back_history_guard(&self) {
            if self.back_guard.try_borrow().is_ok_and(|g| g.uninstalled) {
                return;
            }
            let weak = self.self_weak.borrow().clone();
            let has_overlay = crate::dom::has_open_back_overlay();
            let Ok(mut guard) = self.back_guard.try_borrow_mut() else {
                return;
            };
            let action = guard.plan_sync(&weak, has_overlay);
            drop(guard);
            if !BackHistoryGuard::apply_action(action)
                && let Ok(mut guard) = self.back_guard.try_borrow_mut()
            {
                guard.on_action_failed(action, &weak);
            }
        }

        pub(crate) fn uninstall_back_history_guard(&self) {
            let action = self
                .back_guard
                .try_borrow_mut()
                .map(|mut g| g.plan_uninstall())
                .unwrap_or(BackGuardAction::None);
            let _ = BackHistoryGuard::apply_action(action);
        }

        fn defer_sync_back_history_guard(&self) {
            let Ok(guard) = self.back_guard.try_borrow() else { return };
            if guard.uninstalled || guard.rearm_pending.replace(true) {
                return;
            }
            let weak = self.self_weak.borrow().clone();
            drop(guard);
            let cb = Closure::once_into_js(move || {
                let Some(ctrl) = weak.upgrade() else { return };
                let uninstalled = match ctrl.back_guard.try_borrow() {
                    Ok(g) => {
                        g.rearm_pending.set(false);
                        g.uninstalled
                    }
                    Err(_) => return,
                };
                if !uninstalled {
                    ctrl.sync_back_history_guard();
                }
            });
            nv_tv_defer_after_frame(&cb);
        }

        pub(crate) fn handle_back_guard_popstate(&self) {
            let weak = self.self_weak.borrow().clone();
            let outcome = match self.back_guard.try_borrow_mut() {
                Ok(mut guard) => guard.on_popstate(&weak),
                Err(_) => return,
            };
            match outcome {
                BackPopOutcome::Ignore => {}
                BackPopOutcome::RepushSentinel(tok) => {
                    let action = BackGuardAction::PushSentinel(tok);
                    if !BackHistoryGuard::apply_action(action)
                        && let Ok(mut guard) = self.back_guard.try_borrow_mut()
                    {
                        guard.on_action_failed(action, &weak);
                    }
                }
                BackPopOutcome::HandleBack => {
                    let _ = self.press_back_button(false, 0);
                    // Defer re-sync so async `nvcloserequest` listeners finish closing the
                    // overlay before deciding whether a nested/blocking overlay still needs a
                    // sentinel.
                    self.defer_sync_back_history_guard();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eligibility_targets_android_without_close_watcher_and_yields_to_web_html() {
        assert!(ua_needs_back_history_guard(
            "Mozilla/5.0 (Linux; Android 13; Chromecast) AppleWebKit/537.36 Chrome/124.0.0.0 Safari/537.36"
        ));
        assert!(!ua_needs_back_history_guard(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15"
        ));
        assert!(should_arm_back_guard(false, true, true, false));
        assert!(!should_arm_back_guard(true, true, true, false), "CloseWatcher present");
        assert!(!should_arm_back_guard(false, false, true, false), "desktop UA");
        assert!(!should_arm_back_guard(false, true, false, false), "no open overlay");
        assert!(!should_arm_back_guard(false, true, true, true), "web-html already owns guard");
    }

    #[test]
    fn tv_web_never_pops_web_html_guard_when_state_copies_tv_token() {
        let mut g = BackHistoryGuardState::default();
        let BackGuardAction::PushSentinel(tok) = g.sync(true, false, false) else {
            assert_eq!(g.active_token(), Some(1));
            return;
        };
        assert_eq!(g.active_token(), Some(tok));
        // web-html pushes __nvCloseGuard copying __nvTvBackGuard: tv-web must never PopSentinel.
        assert_eq!(g.sync(false, true, true), BackGuardAction::None);
        assert_eq!(g.active_token(), None);
        assert!(!g.needs_listener());
        assert!(matches!(g.sync(true, false, false), BackGuardAction::PushSentinel(_)));
    }

    #[test]
    fn sentinel_lifecycle_dismissal_nesting_and_failure_recovery() {
        let mut g = BackHistoryGuardState::default();
        assert!(!g.needs_listener());

        // 1. Arm single sentinel for open overlay.
        let tok1 = match g.sync(true, false, false) {
            BackGuardAction::PushSentinel(t) => t,
            other => {
                assert_eq!(other, BackGuardAction::PushSentinel(1));
                return;
            }
        };
        assert_eq!(g.active_token(), Some(tok1));
        assert!(g.needs_listener());
        assert_eq!(g.sync(true, true, false), BackGuardAction::None);

        // 2. Android hardware Back pops sentinel -> HandleBack; re-arm for nested overlay.
        assert_eq!(g.on_popstate(false), BackPopOutcome::HandleBack);
        assert_eq!(g.active_token(), None);
        let tok2 = match g.sync(true, false, false) {
            BackGuardAction::PushSentinel(t) => t,
            other => {
                assert_eq!(other, BackGuardAction::PushSentinel(2));
                return;
            }
        };
        assert_ne!(tok2, tok1);

        // 3. Programmatic close -> PopSentinel; cleanup popstate absorbed cleanly.
        assert_eq!(g.sync(false, true, false), BackGuardAction::PopSentinel);
        assert!(g.needs_listener());
        assert_eq!(g.on_popstate(false), BackPopOutcome::Ignore);
        assert!(!g.needs_listener());

        // 4. Re-open before cleanup popstate settles -> RepushSentinel; forward ignored.
        assert!(matches!(g.sync(true, false, false), BackGuardAction::PushSentinel(_)));
        assert_eq!(g.sync(false, true, false), BackGuardAction::PopSentinel);
        assert_eq!(g.sync(true, true, false), BackGuardAction::None);
        assert!(matches!(g.on_popstate(false), BackPopOutcome::RepushSentinel(_)));
        assert_eq!(g.on_popstate(true), BackPopOutcome::Ignore);
        assert!(g.active_token().is_some());

        // 5. Router pushState relinquishes; sandboxed pushState failure detaches cleanly.
        assert_eq!(g.sync(true, false, false), BackGuardAction::None);
        assert!(!g.needs_listener());
        assert_eq!(g.sync(false, false, false), BackGuardAction::None);
        assert!(matches!(g.sync(true, false, false), BackGuardAction::PushSentinel(_)));
        g.on_push_failed();
        assert!(!g.needs_listener());
        assert_eq!(g.sync(true, false, false), BackGuardAction::None);
    }

    #[test]
    fn uninstall_prevents_deferred_sync_from_resurrecting_sentinel_or_observer() {
        let mut g = BackHistoryGuardState::default();
        assert!(g.should_attach_observer(false, true));
        assert!(matches!(g.sync(true, false, false), BackGuardAction::PushSentinel(_)));
        assert_eq!(g.uninstall(true, false), BackGuardAction::PopSentinel);
        assert!(g.is_uninstalled());
        assert!(!g.should_attach_observer(false, true), "must not re-attach observer");
        assert!(!g.needs_listener());
        assert_eq!(g.sync(true, false, false), BackGuardAction::None);
        assert_eq!(g.on_popstate(false), BackPopOutcome::Ignore);
        assert_eq!(g.uninstall(true, false), BackGuardAction::None);
    }
}
