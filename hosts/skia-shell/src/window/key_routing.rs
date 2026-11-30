//! The shell's pre-dispatch key routing as registered [`InputInterceptor`]s (X1,
//! `nve_engine::ext::input`), in priority order: the inspector toggle (`F12`,
//! `Cmd/Ctrl+Shift+I`), `Escape` cancelling an active drag, `Escape` leaving the inspector's
//! picker / pin, and `Tab` / `Shift+Tab` focus traversal. A consumed key never reaches the app.

use nve_abi::{EventFlags, TimestampUs, ValidatedEvent, ROOT_NODE_ID};
use nve_engine::ext::input::{Disposition, InputInterceptor, InterceptorChain, KEY_DOWN};

use super::session::{now_us, DesktopSession};
use super::{DesktopApp, DesktopHostError};

/// The session's key interceptors (context: the session they act on).
pub(super) type ShellKeyInterceptors<A> = InterceptorChain<DesktopSession<A>>;

/// What the consuming interceptor reported: whether anything changed, or the error it hit.
pub(super) type KeyRouteResult = Result<bool, DesktopHostError>;

struct InspectorToggle;
struct EscapeCancelsDrag;
struct EscapeLeavesInspector;
struct TabMovesFocus;

#[inline]
fn is_escape(ev: &ValidatedEvent<'_>) -> bool {
    ev.key() == nve_abi::CLOSE_KEY_ESCAPE && !ev.repeat() && !ev.is_composing()
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for InspectorToggle {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        let (meta, ctrl, shift, alt) = (ev.meta(), ev.ctrl(), ev.shift(), ev.alt());
        let toggle = (ev.key() == "F12" && !meta && !ctrl && !alt)
            || ((meta || ctrl)
                && shift
                && !alt
                && (ev.key().eq_ignore_ascii_case("i") || ev.code() == "KeyI"));
        if !toggle {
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

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for EscapeCancelsDrag {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if !is_escape(ev) {
            return Disposition::PassThrough;
        }
        match session.cancel_active_drag() {
            Ok(false) => Disposition::PassThrough,
            Ok(true) => Disposition::Consumed,
            Err(err) => {
                session.key_route = Err(err);
                Disposition::Consumed
            }
        }
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for EscapeLeavesInspector {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if is_escape(ev) && session.inspector_escape() {
            Disposition::Consumed
        } else {
            Disposition::PassThrough
        }
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for TabMovesFocus {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if ev.key() != "Tab" || ev.meta() || ev.ctrl() || ev.alt() {
            return Disposition::PassThrough;
        }
        match session.handle_tab_focus(ev.shift()) {
            Ok(false) => Disposition::PassThrough,
            Ok(true) => Disposition::Consumed,
            Err(err) => {
                session.key_route = Err(err);
                Disposition::Consumed
            }
        }
    }
}

impl<A: DesktopApp> DesktopSession<A> {
    /// The built-in shell interceptors, in priority order.
    pub(super) fn shell_key_interceptors() -> ShellKeyInterceptors<A> {
        let mut chain = ShellKeyInterceptors::<A>::new();
        chain.push(KEY_DOWN, Box::new(InspectorToggle));
        chain.push(KEY_DOWN, Box::new(EscapeCancelsDrag));
        chain.push(KEY_DOWN, Box::new(EscapeLeavesInspector));
        chain.push(KEY_DOWN, Box::new(TabMovesFocus));
        chain
    }

    /// Runs the key interceptors on one key down: `Some` with the consuming interceptor's result,
    /// `None` when the key passes through to the app. Zero allocations once warm.
    pub(super) fn intercept_key_down(&mut self, key: &str, code: &str, flags: EventFlags) -> Option<KeyRouteResult> {
        let mut batch = std::mem::take(&mut self.key_route_batch);
        let mut chain = std::mem::take(&mut self.key_interceptors);
        batch.clear();
        batch.push_key_down(self.surface_id, ROOT_NODE_ID, TimestampUs(now_us()), key, code, flags, 0);
        self.key_route = Ok(true);
        let consumed = batch
            .as_validated()
            .get(0)
            .is_some_and(|ev| chain.intercept(&ev, self).is_consumed());
        self.key_interceptors = chain;
        self.key_route_batch = batch;
        consumed.then(|| std::mem::replace(&mut self.key_route, Ok(true)))
    }
}
