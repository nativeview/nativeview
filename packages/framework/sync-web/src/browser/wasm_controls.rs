//! Lifecycle, ticket-rotation, and status control helpers for [`super::BrowserSyncClient`] on
//! `wasm32-unknown-unknown`.

use std::rc::Rc;

use super::wasm_impl::{
    close_transport_local, ensure_presence_loop_running, start_transport, BrowserSyncInner,
    BrowserSyncState, ShutdownDrainGuard,
};
use super::BrowserSyncClock;
use crate::config::{ActiveTransportKind, WebSyncError};
use crate::driver::{DriverAction, DriverPhase};

pub(crate) fn shutdown_inner(state: &Rc<BrowserSyncState>) {
    state.pending_shutdown.set(true);
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    state.pending_shutdown.set(false);
    if st.closed {
        return;
    }
    st.closed = true;
    {
        let BrowserSyncInner {
            driver,
            room,
            transport,
            ..
        } = &mut *st;
        let _ = room.with_client_mut(|c| {
            let _ = driver.on_pagehide(c, now, |act| match act {
                DriverAction::SendReliable(b) => {
                    if let Some(tr) = transport.as_ref() {
                        tr.send_reliable(b);
                    }
                }
                DriverAction::SendDatagram(b) => {
                    if let Some(tr) = transport.as_ref() {
                        tr.send_datagram(b);
                    }
                }
                DriverAction::CloseTransport | DriverAction::Connect(_) => {}
            });
        });
    }
    st.loop_guard.take();
    close_transport_local(&mut st, now, false);
}

pub(crate) fn go_offline_inner(state: &Rc<BrowserSyncState>) -> bool {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return false;
    };
    if st.closed {
        return false;
    }
    st.loop_guard.take();
    let paused = {
        let BrowserSyncInner { driver, room, .. } = &mut *st;
        room.with_client_mut(|c| driver.go_offline(c))
            .unwrap_or(false)
    };
    close_transport_local(&mut st, now, false);
    paused
}

pub(crate) fn set_upgrade_ticket_inner(
    state: &Rc<BrowserSyncState>,
    ticket: impl Into<String>,
) -> Result<(), WebSyncError> {
    let _guard = ShutdownDrainGuard(state);
    let mut st = state
        .inner
        .try_borrow_mut()
        .map_err(|_| WebSyncError::Transport("browser sync driver busy".to_owned()))?;
    if st.closed || state.pending_shutdown.get() {
        return Err(WebSyncError::Transport(
            "browser sync client already closed".to_owned(),
        ));
    }
    st.driver.set_upgrade_ticket(ticket)
}

pub(crate) fn reconnect_inner(state: &Rc<BrowserSyncState>) -> Result<(), WebSyncError> {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let kind = {
        let _guard = ShutdownDrainGuard(state);
        let mut st = state
            .inner
            .try_borrow_mut()
            .map_err(|_| WebSyncError::Transport("browser sync driver busy".to_owned()))?;
        if st.closed || state.pending_shutdown.get() {
            return Err(WebSyncError::Transport(
                "browser sync client already closed".to_owned(),
            ));
        }
        let BrowserSyncInner { driver, room, .. } = &mut *st;
        room.with_client_mut(|c| driver.reconnect(c, now))
            .ok_or(WebSyncError::InvalidConfig(
                "RoomHandle must wrap a SyncClient for BrowserSyncClient",
            ))??
    };
    if state.pending_shutdown.get() {
        shutdown_inner(state);
        return Err(WebSyncError::Transport(
            "browser sync client already closed".to_owned(),
        ));
    }
    ensure_presence_loop_running(state);
    if let Err(err) = start_transport(state, kind) {
        let _guard = ShutdownDrainGuard(state);
        if let Ok(mut st) = state.inner.try_borrow_mut()
            && !st.closed
        {
            close_transport_local(&mut st, now, true);
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) fn phase_inner(state: &Rc<BrowserSyncState>) -> DriverPhase {
    state
        .inner
        .try_borrow()
        .map(|st| st.driver.phase())
        .unwrap_or(DriverPhase::Closed)
}

pub(crate) fn is_offline_inner(state: &Rc<BrowserSyncState>) -> bool {
    state
        .inner
        .try_borrow()
        .map(|st| st.driver.is_offline())
        .unwrap_or(false)
}

pub(crate) fn active_transport_inner(
    state: &Rc<BrowserSyncState>,
) -> Option<ActiveTransportKind> {
    state
        .inner
        .try_borrow()
        .ok()
        .and_then(|st| match st.driver.phase() {
            DriverPhase::Connecting { transport }
            | DriverPhase::Handshaking { transport }
            | DriverPhase::Ready { transport, .. } => Some(transport),
            DriverPhase::Disconnected | DriverPhase::Reconnecting { .. } | DriverPhase::Closed => {
                None
            }
        })
}

pub(crate) fn request_digest_inner(state: &Rc<BrowserSyncState>) {
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed {
        return;
    }
    let BrowserSyncInner {
        driver,
        room,
        transport,
        ..
    } = &mut *st;
    let _ = room.with_client_mut(|c| {
        c.enqueue_digest();
        if let Some(tr) = transport.as_ref() {
            let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
        }
    });
}
