//! Chrome 120–125 Android Back fallback when `window.CloseWatcher` is absent: pushes at most one
//! sentinel `history` entry on Android/mobile-back browsers while any overlay claims Back,
//! preserves existing plain-object `history.state` fields, intercepts `popstate` to dismiss the
//! topmost overlay (or swallow Back on a non-escapable modal), and cleanly pops the sentinel when
//! the last overlay closes without stacking sentinels or breaking regular history navigation.

/// Action returned by [`HistoryGuardState::sync`] for the browser `window.history` bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryAction {
    /// Leave `window.history` untouched.
    None,
    /// Push `{ ...curPlainState, __nvCloseGuard: token }` with an unchanged URL (`history.pushState`).
    PushSentinel(u32),
    /// Pop the active sentinel entry (`history.back()`).
    PopSentinel,
}

/// Action returned by [`HistoryGuardState::on_popstate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopAction {
    /// Ignore (absorbed programmatic cleanup pop, Forward onto sentinel, or unrelated history move).
    Ignore,
    /// Programmatic cleanup finished while overlays reopened: re-push a fresh sentinel.
    RepushSentinel(u32),
    /// User Back gesture popped our sentinel: dismiss the topmost overlay (or swallow if modal).
    DismissTopmost,
}

/// Returns `true` when `user_agent` identifies an Android browser/WebView whose hardware/gesture
/// Back navigates history when `window.CloseWatcher` is absent (e.g. Chrome 120–125 on Android).
/// Desktop Safari/Firefox have no Back gesture tied to CloseWatcher and must not push history
/// entries (which would destroy the user's forward history stack on every dialog/popover).
#[inline]
pub(crate) fn ua_needs_history_back_guard(user_agent: &str) -> bool {
    user_agent
        .as_bytes()
        .windows(7)
        .any(|w| w.eq_ignore_ascii_case(b"android"))
}

/// Pure state machine tracking our single sentinel `window.history` entry.
#[derive(Debug, Default)]
pub(crate) struct HistoryGuardState {
    sentinel_active: bool,
    pending_cleanup_pops: u32,
    want_active: bool,
    /// Set when the app calls `history.pushState` / `replaceState` while an overlay stays open,
    /// or when `pushState` fails (sandboxed iframe), so we never stack orphaned sentinels or
    /// keep retrying while the current overlay session remains open. Cleared when `!want_active`.
    relinquished: bool,
    next_token: u32,
    active_token: Option<u32>,
}

impl HistoryGuardState {
    /// Currently active sentinel token, if one is pushed.
    #[inline]
    pub(crate) fn active_token(&self) -> Option<u32> {
        self.active_token
    }

    /// Whether a `popstate` listener must remain attached. Only true while a sentinel is actually
    /// pushed or a programmatic cleanup pop is in flight (never leaks in sandboxed iframes).
    #[inline]
    pub(crate) fn needs_listener(&self) -> bool {
        self.sentinel_active || self.pending_cleanup_pops > 0
    }

    fn alloc_token(&mut self) -> u32 {
        let mut next = self.next_token.wrapping_add(1);
        if next == 0 {
            next = 1;
        }
        self.next_token = next;
        next
    }

    /// Reconciles history guard state with `want_active` (whether Android `!CloseWatcher` and any
    /// open overlay claims Back) and `state_matches_active` (`history.state.__nvCloseGuard == active_token`).
    pub(crate) fn sync(&mut self, want_active: bool, state_matches_active: bool) -> HistoryAction {
        self.want_active = want_active;
        if want_active {
            if self.sentinel_active {
                if state_matches_active {
                    return HistoryAction::None;
                }
                // App called `history.pushState` / `replaceState` while this overlay stayed open:
                // relinquish guard ownership instead of stacking orphaned sentinels on every sync.
                self.sentinel_active = false;
                self.active_token = None;
                self.relinquished = true;
                return HistoryAction::None;
            }
            if self.relinquished || self.pending_cleanup_pops > 0 {
                // Wait for the session to close or for in-flight programmatic cleanup to settle.
                return HistoryAction::None;
            }
            let tok = self.alloc_token();
            self.sentinel_active = true;
            self.active_token = Some(tok);
            HistoryAction::PushSentinel(tok)
        } else {
            self.relinquished = false;
            if self.sentinel_active {
                self.sentinel_active = false;
                self.active_token = None;
                if state_matches_active {
                    self.pending_cleanup_pops = self.pending_cleanup_pops.saturating_add(1);
                    HistoryAction::PopSentinel
                } else {
                    // App navigated elsewhere while the overlay was open: never pop its route.
                    HistoryAction::None
                }
            } else {
                HistoryAction::None
            }
        }
    }

    /// Clears active sentinel flags when `history.pushState` fails (e.g. opaque origin / sandbox)
    /// and suppresses repeat push attempts until overlays close.
    pub(crate) fn on_push_failed(&mut self) {
        self.sentinel_active = false;
        self.active_token = None;
        self.relinquished = true;
    }

    /// Clears a pending cleanup pop if `history.back()` threw synchronously.
    pub(crate) fn on_pop_failed(&mut self) {
        self.pending_cleanup_pops = self.pending_cleanup_pops.saturating_sub(1);
    }

    /// Processes a `window` `popstate` event given `state_matches_active`.
    pub(crate) fn on_popstate(&mut self, state_matches_active: bool) -> PopAction {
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
                return PopAction::RepushSentinel(tok);
            }
            return PopAction::Ignore;
        }
        if !self.sentinel_active {
            return PopAction::Ignore;
        }
        if state_matches_active {
            // Landed on (not popped off) our active sentinel (e.g. Forward or hash move).
            return PopAction::Ignore;
        }
        self.sentinel_active = false;
        self.active_token = None;
        PopAction::DismissTopmost
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::{
    HistoryGuard, apply_history_action, current_state_token, needs_history_back_guard,
};

#[cfg(target_arch = "wasm32")]
mod live {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::wasm_bindgen;

    use super::{HistoryAction, HistoryGuardState, ua_needs_history_back_guard};

    #[wasm_bindgen(inline_js = "
export function nv_history_push_guard(token) {
  try {
    const cur = window.history.state;
    if (cur && typeof cur === 'object' && !Array.isArray(cur) && Object.getPrototypeOf(cur) === Object.prototype) {
      try {
        window.history.pushState(Object.assign({}, cur, { __nvCloseGuard: token }), '');
        return true;
      } catch (_) {}
    }
    window.history.pushState({ __nvCloseGuard: token }, '');
    return true;
  } catch (_) {
    return false;
  }
}
export function nv_history_pop_guard() {
  try {
    window.history.back();
    return true;
  } catch (_) {
    return false;
  }
}
export function nv_history_state_token() {
  try {
    const s = window.history.state;
    return (s && typeof s === 'object' && typeof s.__nvCloseGuard === 'number')
      ? (s.__nvCloseGuard >>> 0)
      : 0;
  } catch (_) {
    return 0;
  }
}
export function nv_navigator_user_agent() {
  try {
    const nav = window.navigator;
    if (nav && nav.userAgentData && typeof nav.userAgentData.platform === 'string' && nav.userAgentData.platform.toLowerCase() === 'android') {
      return 'Android';
    }
    return (nav && typeof nav.userAgent === 'string') ? nav.userAgent : '';
  } catch (_) {
    return '';
  }
}
")]
    extern "C" {
        fn nv_history_push_guard(token: u32) -> bool;
        fn nv_history_pop_guard() -> bool;
        fn nv_history_state_token() -> u32;
        fn nv_navigator_user_agent() -> String;
    }

    /// Whether the current browser needs the Android Back history sentinel when `CloseWatcher` is absent.
    pub(crate) fn needs_history_back_guard() -> bool {
        ua_needs_history_back_guard(&nv_navigator_user_agent())
    }

    /// Reads `window.history.state.__nvCloseGuard` (`0` when absent or unreadable).
    pub(crate) fn current_state_token() -> u32 {
        nv_history_state_token()
    }

    /// Executes a [`HistoryAction`] outside any `TOP_LAYER` borrow, returning `false` if the
    /// browser rejected the history mutation.
    pub(crate) fn apply_history_action(action: HistoryAction) -> bool {
        match action {
            HistoryAction::None => true,
            HistoryAction::PushSentinel(tok) => nv_history_push_guard(tok),
            HistoryAction::PopSentinel => nv_history_pop_guard(),
        }
    }

    /// Owned `window` `popstate` listener; removed on drop.
    struct PopStateListener(Closure<dyn Fn(web_sys::Event)>);

    impl PopStateListener {
        fn attach(f: fn(web_sys::Event)) -> Option<Self> {
            let win = web_sys::window()?;
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(f);
            win.add_event_listener_with_callback("popstate", cb.as_ref().unchecked_ref())
                .ok()?;
            Some(Self(cb))
        }
    }

    impl Drop for PopStateListener {
        fn drop(&mut self) {
            if let Some(win) = web_sys::window() {
                let _ = win
                    .remove_event_listener_with_callback("popstate", self.0.as_ref().unchecked_ref());
            }
        }
    }

    /// Live `wasm32` history guard pairing [`HistoryGuardState`] with a lazy `popstate` listener.
    #[derive(Default)]
    pub(crate) struct HistoryGuard {
        pub(crate) state: HistoryGuardState,
        listener: Option<PopStateListener>,
    }

    impl HistoryGuard {
        /// Reconciles `state` and attaches / detaches the `popstate` listener as needed.
        pub(crate) fn sync(
            &mut self,
            want_active: bool,
            on_pop: fn(web_sys::Event),
        ) -> HistoryAction {
            let tok = current_state_token();
            let matches = self.state.active_token().is_some_and(|t| t == tok);
            let action = self.state.sync(want_active, matches);
            self.sync_listener(on_pop);
            action
        }

        pub(crate) fn sync_listener(&mut self, on_pop: fn(web_sys::Event)) {
            let want = self.state.needs_listener();
            if want != self.listener.is_some() {
                self.listener = want.then(|| PopStateListener::attach(on_pop)).flatten();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ua_detection_targets_android_and_skips_desktop_browsers() {
        assert!(ua_needs_history_back_guard(
            "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/124.0.0.0 Mobile Safari/537.36"
        ));
        assert!(ua_needs_history_back_guard("Android"));
        assert!(!ua_needs_history_back_guard(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15"
        ));
        assert!(!ua_needs_history_back_guard(
            "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0"
        ));
        assert!(!ua_needs_history_back_guard(""));
    }

    #[test]
    fn push_and_programmatic_close_pops_cleanly_and_absorbs_popstate() {
        let mut g = HistoryGuardState::default();
        assert!(!g.needs_listener());

        let tok = match g.sync(true, false) {
            HistoryAction::PushSentinel(t) => t,
            other => panic!("expected PushSentinel, got {other:?}"),
        };
        assert_eq!(g.active_token(), Some(tok));
        assert!(g.needs_listener());

        assert_eq!(g.sync(true, true), HistoryAction::None);

        assert_eq!(g.sync(false, true), HistoryAction::PopSentinel);
        assert_eq!(g.active_token(), None);
        assert!(g.needs_listener(), "listener stays armed to absorb the async cleanup popstate");

        assert_eq!(g.on_popstate(false), PopAction::Ignore);
        assert!(!g.needs_listener());
    }

    #[test]
    fn user_back_dismisses_and_rearms_for_nested_overlays_without_leaking() {
        let mut g = HistoryGuardState::default();
        let tok1 = match g.sync(true, false) {
            HistoryAction::PushSentinel(t) => t,
            other => panic!("{other:?}"),
        };
        assert_ne!(tok1, 0);

        assert_eq!(g.on_popstate(false), PopAction::DismissTopmost);
        assert_eq!(g.active_token(), None);

        let tok2 = match g.sync(true, false) {
            HistoryAction::PushSentinel(t) => t,
            other => panic!("{other:?}"),
        };
        assert_ne!(tok2, tok1);

        assert_eq!(g.on_popstate(false), PopAction::DismissTopmost);
        assert_eq!(g.sync(false, false), HistoryAction::None);
        assert!(!g.needs_listener());
    }

    #[test]
    fn reopen_before_cleanup_popstate_reuses_cycle_without_double_push() {
        let mut g = HistoryGuardState::default();
        assert!(matches!(g.sync(true, false), HistoryAction::PushSentinel(_)));
        assert_eq!(g.sync(false, true), HistoryAction::PopSentinel);
        assert_eq!(g.sync(true, true), HistoryAction::None);
        assert!(matches!(g.on_popstate(false), PopAction::RepushSentinel(_)));
        assert!(g.active_token().is_some());
    }

    #[test]
    fn app_router_push_or_replace_while_open_never_stacks_sentinels_or_pops_app_route() {
        let mut g = HistoryGuardState::default();
        assert!(matches!(g.sync(true, false), HistoryAction::PushSentinel(_)));
        // App called history.replaceState / pushState while overlay stayed open -> relinquish, no stack!
        assert_eq!(g.sync(true, false), HistoryAction::None);
        assert_eq!(g.active_token(), None);
        assert!(!g.needs_listener());
        // Repeated commits while overlay stays open still push nothing.
        assert_eq!(g.sync(true, false), HistoryAction::None);
        // Closing overlay never pops the app's route.
        assert_eq!(g.sync(false, false), HistoryAction::None);
        // Opening a fresh overlay later re-enables the guard cleanly.
        assert!(matches!(g.sync(true, false), HistoryAction::PushSentinel(_)));
    }

    #[test]
    fn forward_onto_active_sentinel_and_failed_push_release_listener() {
        let mut g = HistoryGuardState::default();
        assert!(matches!(g.sync(true, false), HistoryAction::PushSentinel(_)));
        assert_eq!(g.on_popstate(true), PopAction::Ignore);
        assert!(g.active_token().is_some());

        // Sandboxed iframe where pushState fails: listener detaches immediately and never retries in same session.
        let mut g2 = HistoryGuardState::default();
        assert!(matches!(g2.sync(true, false), HistoryAction::PushSentinel(_)));
        g2.on_push_failed();
        assert_eq!(g2.active_token(), None);
        assert!(!g2.needs_listener(), "failed pushState must not leak a dead popstate listener");
        assert_eq!(g2.sync(true, false), HistoryAction::None, "must not retry failed pushState every commit");
        assert_eq!(g2.sync(false, false), HistoryAction::None);
    }
}
