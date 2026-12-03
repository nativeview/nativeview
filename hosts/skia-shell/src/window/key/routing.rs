//! The shell's pre-dispatch key routing as registered [`InputInterceptor`]s (X1,
//! `nve_engine::ext::input`), in priority order: the inspector toggle
//! ([`InspectorFlags::is_toggle_shortcut`]), a close key cancelling an active drag, a close key
//! leaving the inspector's picker / pin, and `Tab` / `Shift+Tab` focus traversal. A consumed
//! key never reaches the app. The policies they bind live in the session's drag, inspector and
//! focus code (moving out with S9 / S10 / S12); this file only orders them.

use std::cell::RefCell;
use std::rc::Rc;

use nve_abi::ValidatedEvent;
use nve_engine::ext::input::{Disposition, InputInterceptor, InterceptorChain, KEY_DOWN};
use nve_layout::InspectorFlags;

use crate::window::session::DesktopSession;
use crate::window::{DesktopApp, DesktopHostError};

/// The session's key interceptors (context: the session they act on), shared so they run
/// through the re-entrant [`InterceptorChain::intercept_shared`].
pub(crate) type ShellKeyInterceptors<A> = Rc<RefCell<InterceptorChain<DesktopSession<A>>>>;

/// What the consuming interceptor reported: whether anything changed, or the error it hit.
pub(crate) type KeyRouteResult = Result<bool, DesktopHostError>;

struct InspectorToggle;
struct CloseKeyCancelsDrag;
struct CloseKeyLeavesInspector;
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

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for InspectorToggle {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if !InspectorFlags::is_toggle_shortcut(ev.key(), ev.code(), ev.flags()) {
            return Disposition::PassThrough;
        }
        // Held keys never strobe the inspector, and never reach the app either.
        if ev.repeat() || ev.is_composing() {
            session.key_route = Ok(false);
        } else {
            let _ = session.toggle_inspector();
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

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for CloseKeyLeavesInspector {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        let left = ev.is_close_request_key_down() && session.inspector_escape();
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

impl<A: DesktopApp> DesktopSession<A> {
    /// The built-in shell interceptors, in priority order.
    pub(crate) fn shell_key_interceptors() -> ShellKeyInterceptors<A> {
        let mut chain = InterceptorChain::<Self>::new();
        chain.push(KEY_DOWN, Box::new(InspectorToggle));
        chain.push(KEY_DOWN, Box::new(CloseKeyCancelsDrag));
        chain.push(KEY_DOWN, Box::new(CloseKeyLeavesInspector));
        chain.push(KEY_DOWN, Box::new(TabMovesFocus));
        Rc::new(RefCell::new(chain))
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

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
