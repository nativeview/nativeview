//! Pre-dispatch key routing as registered [`InputInterceptor`]s (X1, `nativeview_engine::ext::input`),
//! in priority order: debug overlay shortcut, a close key cancelling an active drag, a close key
//! leaving the debug overlay pick/pin mode, and `Tab` / `Shift+Tab` focus traversal. A consumed
//! key never reaches the app.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::ValidatedEvent;
use nativeview_engine::ext::input::{
    Disposition, InputHookId, InputInterceptor, InputKinds, InputPriority, InterceptorChain,
    KEY_DOWN,
};

use crate::session::DesktopSession;
use crate::{DesktopApp, DesktopHostError};

/// The session's key interceptors (context: the session they act on), shared so they run
/// through the re-entrant [`InterceptorChain::intercept_shared`].
pub(crate) type ShellKeyInterceptors<A> = Rc<RefCell<InterceptorChain<DesktopSession<A>>>>;

/// What the consuming interceptor reported: whether anything changed, or the error it hit.
pub(crate) type KeyRouteResult = Result<bool, DesktopHostError>;

struct DebugOverlayShortcut;
struct CloseKeyCancelsDrag;
struct CloseKeyLeavesDebugOverlay;
struct TabMovesFocus;

/// A session operation's result as a disposition: `Ok(false)` passes the key on, anything else
/// consumes it (an error is kept for the caller).
fn consume_on<A: DesktopApp>(session: &mut DesktopSession<A>, result: KeyRouteResult) -> Disposition {
    match result {
        Ok(false) => return Disposition::PassThrough,
        Ok(true) => {}
        Err(err) => session.key_route = Err(err),
    }
    Disposition::Consumed
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for DebugOverlayShortcut {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if !session
            .debug_overlay()
            .is_shortcut(ev.key(), ev.code(), ev.flags())
        {
            return Disposition::PassThrough;
        }
        // Held keys never strobe the debug overlay, and never reach the app either.
        if ev.repeat() || ev.is_composing() {
            session.key_route = Ok(false);
        } else {
            let _ = session.flip_debug_overlay();
        }
        Disposition::Consumed
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for CloseKeyCancelsDrag {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if !ev.is_close_request_key_down() {
            return Disposition::PassThrough;
        }
        let cancelled = session.cancel_active_drag();
        consume_on(session, cancelled)
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for CloseKeyLeavesDebugOverlay {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        let left = ev.is_close_request_key_down() && session.debug_overlay_escape();
        consume_on(session, Ok(left))
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for TabMovesFocus {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if ev.key() != "Tab" || ev.meta() || ev.ctrl() || ev.alt() {
            return Disposition::PassThrough;
        }
        let moved = session.handle_tab_focus(ev.shift());
        consume_on(session, moved)
    }
}

/// Priority band for canceling an active drag on close keys (after [`InputPriority::HIGH`]).
pub const PRIORITY_CLOSE_CANCELS_DRAG: InputPriority = InputPriority(50);
/// Priority band for leaving debug-overlay pick/pin mode on close keys.
pub const PRIORITY_CLOSE_LEAVES_DEBUG: InputPriority = InputPriority(25);

impl<A: DesktopApp> DesktopSession<A> {
    /// The built-in shell interceptors in explicit [`InputPriority`] bands:
    /// `DebugOverlayShortcut` (`HIGH`) > `CloseKeyCancelsDrag` (`50`) >
    /// `CloseKeyLeavesDebugOverlay` (`25`) > user `NORMAL` hooks > `TabMovesFocus` (`LOW`).
    pub(crate) fn shell_key_interceptors() -> ShellKeyInterceptors<A> {
        let mut chain = InterceptorChain::<Self>::new();
        chain.push_with_priority(KEY_DOWN, InputPriority::HIGH, Box::new(DebugOverlayShortcut));
        chain.push_with_priority(
            KEY_DOWN,
            PRIORITY_CLOSE_CANCELS_DRAG,
            Box::new(CloseKeyCancelsDrag),
        );
        chain.push_with_priority(
            KEY_DOWN,
            PRIORITY_CLOSE_LEAVES_DEBUG,
            Box::new(CloseKeyLeavesDebugOverlay),
        );
        chain.push_with_priority(KEY_DOWN, InputPriority::LOW, Box::new(TabMovesFocus));
        Rc::new(RefCell::new(chain))
    }

    /// Registers a pre-dispatch [`InputInterceptor`] on this session's key-down chain at
    /// [`InputPriority::NORMAL`].
    pub fn push_key_interceptor(
        &self,
        kinds: InputKinds,
        interceptor: Box<dyn InputInterceptor<Self>>,
    ) -> InputHookId {
        self.push_key_interceptor_with_priority(kinds, InputPriority::NORMAL, interceptor)
    }

    /// Registers a pre-dispatch [`InputInterceptor`] on this session's key-down chain with an
    /// explicit [`InputPriority`] band.
    pub fn push_key_interceptor_with_priority(
        &self,
        kinds: InputKinds,
        priority: InputPriority,
        interceptor: Box<dyn InputInterceptor<Self>>,
    ) -> InputHookId {
        self.key_interceptors
            .borrow_mut()
            .push_with_priority(kinds, priority, interceptor)
    }

    /// Number of registered key-down interceptors on this session.
    pub fn key_interceptor_count(&self) -> usize {
        self.key_interceptors.borrow().len()
    }

    /// Runs the key interceptors on `ev` (the key down the app gets next when they pass it on):
    /// `Some` with the consuming interceptor's result. An interceptor may register or remove
    /// interceptors or handle a nested key down while it runs (that one skips the running
    /// interceptor); no registration is lost. Zero allocations.
    pub(crate) fn intercept_key_down(&mut self, ev: &ValidatedEvent<'_>) -> Option<KeyRouteResult> {
        let chain = Rc::clone(&self.key_interceptors);
        self.key_route = Ok(true);
        let consumed = InterceptorChain::intercept_shared(&chain, ev, self).is_consumed();
        consumed.then(|| std::mem::replace(&mut self.key_route, Ok(true)))
    }
}
