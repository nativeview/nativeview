//! `wasm32-unknown-unknown` browser runtime behind [`super::BrowserSyncClient`].

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_sync::{OutboundWakeKind, RoomHandle, Shared};

use super::wasm_controls::shutdown_inner;
use super::BrowserSyncClock;
use crate::config::{ActiveTransportKind, WebSyncConfig, WebSyncError};
use crate::deframer::WireStreamDeframer;
use crate::driver::{DriverAction, DriverIngestResult, WebSyncDriver};
use crate::js_transport::{
    attach_page_lifecycle, detect_wasm_capabilities, open_websocket, open_webtransport,
    start_presence_loop, LiveBrowserTransport, PageLifecycleGuard, PresenceLoopGuard,
};

pub(super) struct BrowserSyncState {
    pub(super) inner: RefCell<BrowserSyncInner>,
    /// Set whenever `shutdown_inner` is requested (including re-entrantly during an active
    /// `RefCell` borrow) so teardown executes immediately once the outer borrow ends, breaking the
    /// `Rc<BrowserSyncState>` <-> `LiveBrowserTransport` closure cycle.
    pub(super) pending_shutdown: Cell<bool>,
}

pub(super) struct BrowserSyncInner {
    pub(super) driver: WebSyncDriver,
    pub(super) deframer: WireStreamDeframer,
    pub(super) room: RoomHandle,
    pub(super) transport: Option<LiveBrowserTransport>,
    pub(super) loop_guard: Option<PresenceLoopGuard>,
    pub(super) gen_seq: u64,
    pub(super) closed: bool,
}

/// RAII guard declared BEFORE borrowing `state.inner` so its `Drop` runs AFTER `RefMut` releases,
/// draining any re-entrant `shutdown_inner` request that hit `try_borrow_mut()` contention.
pub(super) struct ShutdownDrainGuard<'a>(pub(super) &'a Rc<BrowserSyncState>);

impl Drop for ShutdownDrainGuard<'_> {
    fn drop(&mut self) {
        if self.0.pending_shutdown.get() {
            shutdown_inner(self.0);
        }
    }
}

pub(super) fn ensure_presence_loop_running(state: &Rc<BrowserSyncState>) {
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.loop_guard.is_some() {
        return;
    }
    let weak = Rc::downgrade(state);
    st.loop_guard = Some(start_presence_loop(33, move || {
        if let Some(rc) = weak.upgrade() {
            flush_tick(&rc);
        }
    }));
}

pub(crate) fn connect_browser(
    config: WebSyncConfig,
    room: RoomHandle,
) -> Result<(Rc<BrowserSyncState>, u64, PageLifecycleGuard), WebSyncError> {
    room.set_clock(Shared::new(BrowserSyncClock::new()));
    let caps = detect_wasm_capabilities();
    let max_frame = config.max_frame_bytes;
    let driver = WebSyncDriver::new(config, caps);
    let state = Rc::new(BrowserSyncState {
        inner: RefCell::new(BrowserSyncInner {
            driver,
            deframer: WireStreamDeframer::new(max_frame),
            room: room.clone(),
            transport: None,
            loop_guard: None,
            gen_seq: 0,
            closed: false,
        }),
        pending_shutdown: Cell::new(false),
    });

    let initial_transport = state.inner.borrow_mut().driver.begin_connect()?;
    start_transport(&state, initial_transport)?;

    let state_out = Rc::clone(&state);
    let outbound_token = room.set_outbound_callback(Shared::new(move |kind| match kind {
        OutboundWakeKind::Presence => flush_tick(&state_out),
        OutboundWakeKind::SyncDelta | OutboundWakeKind::Lifecycle => flush_sync_now(&state_out),
    }));

    let state_ph = Rc::clone(&state);
    let state_vis = Rc::clone(&state);
    let lifecycle = attach_page_lifecycle(
        move || shutdown_inner(&state_ph),
        move |hidden| on_visibility(&state_vis, hidden),
    );

    ensure_presence_loop_running(&state);

    Ok((state, outbound_token, lifecycle))
}

pub(super) fn close_transport_local(
    st: &mut BrowserSyncInner,
    now_ms: u64,
    notify_driver_closed: bool,
) {
    st.gen_seq = st.gen_seq.wrapping_add(1);
    st.deframer.reset();
    if let Some(tr) = st.transport.take() {
        tr.close();
    }
    if notify_driver_closed {
        let BrowserSyncInner { driver, room, .. } = st;
        let _ = room.with_client_mut(|c| {
            let _ = driver.on_transport_closed(c, now_ms);
        });
    }
}

fn start_transport_or_retry(
    state: &Rc<BrowserSyncState>,
    kind: ActiveTransportKind,
    now_ms: u64,
) {
    if state.pending_shutdown.get() {
        shutdown_inner(state);
        return;
    }
    if start_transport(state, kind).is_err() {
        let _guard = ShutdownDrainGuard(state);
        if let Ok(mut st) = state.inner.try_borrow_mut()
            && !st.closed
        {
            close_transport_local(&mut st, now_ms, true);
        }
    }
}

pub(super) fn start_transport(
    state: &Rc<BrowserSyncState>,
    kind: ActiveTransportKind,
) -> Result<(), WebSyncError> {
    let _guard = ShutdownDrainGuard(state);
    let (gen_id, ws_url, ws_protocols, wt_url, cert_hash) = {
        let mut st = state.inner.borrow_mut();
        if st.closed || state.pending_shutdown.get() {
            return Ok(());
        }
        let ws_protocols = st.driver.config().ws_subprotocols()?;
        st.gen_seq = st.gen_seq.wrapping_add(1);
        st.deframer.reset();
        if let Some(old) = st.transport.take() {
            old.close();
        }
        (
            st.gen_seq,
            st.driver.config().ws_url.clone(),
            ws_protocols,
            st.driver.config().webtransport_url.clone(),
            st.driver.config().cert_hash,
        )
    };

    let live = match kind {
        ActiveTransportKind::WebSocket => {
            let i_open = Rc::clone(state);
            let i_bin = Rc::clone(state);
            let i_close = Rc::clone(state);
            let ws = open_websocket(
                &ws_url,
                &ws_protocols,
                move || on_open(&i_open, gen_id, ActiveTransportKind::WebSocket, false),
                move |bytes| on_ws_binary(&i_bin, gen_id, &bytes),
                move || on_closed(&i_close, gen_id),
            )?;
            LiveBrowserTransport::Ws(ws)
        }
        ActiveTransportKind::WebTransport => {
            let url = wt_url.unwrap_or(ws_url);
            let i_open = Rc::clone(state);
            let i_chunk = Rc::clone(state);
            let i_dgram = Rc::clone(state);
            let i_close = Rc::clone(state);
            let wt = open_webtransport(
                &url,
                cert_hash.as_ref(),
                move |has_dgrams| {
                    on_open(&i_open, gen_id, ActiveTransportKind::WebTransport, has_dgrams);
                },
                move |chunk| on_wt_chunk(&i_chunk, gen_id, &chunk),
                move |dgram| on_wt_datagram(&i_dgram, gen_id, &dgram),
                move || on_closed(&i_close, gen_id),
            );
            LiveBrowserTransport::Wt(wt)
        }
    };

    {
        let mut st = state.inner.borrow_mut();
        if st.closed || state.pending_shutdown.get() {
            live.close();
            return Ok(());
        }
        st.transport = Some(live);
    }
    Ok(())
}

fn on_open(
    state: &Rc<BrowserSyncState>,
    gen_id: u64,
    kind: ActiveTransportKind,
    has_dgrams: bool,
) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.gen_seq != gen_id {
        return;
    }
    let mut failed = false;
    {
        let BrowserSyncInner {
            driver,
            room,
            transport,
            ..
        } = &mut *st;
        let open_res = room.with_client_mut(|c| {
            driver.on_transport_open_with_room(kind, has_dgrams, c, now, |bytes| {
                if let Some(tr) = transport.as_ref() {
                    tr.send_reliable(bytes);
                }
            })
        });
        match open_res {
            Some(Ok(_)) => {}
            Some(Err(_)) => failed = true,
            None => match driver.on_transport_open_with_datagrams(kind, has_dgrams, now) {
                Ok(hello) => {
                    if let Some(tr) = transport.as_ref() {
                        tr.send_reliable(&hello);
                    }
                }
                Err(_) => failed = true,
            },
        }
    }
    if failed {
        close_transport_local(&mut st, now, true);
    }
}

fn on_ws_binary(
    state: &Rc<BrowserSyncState>,
    gen_id: u64,
    bytes: &[u8],
) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.gen_seq != gen_id {
        return;
    }
    let mut fatal_err = false;
    let mut close_no_reenter = false;
    {
        let BrowserSyncInner {
            driver,
            room,
            transport,
            ..
        } = &mut *st;
        let _ = room.with_client_mut(|c| match driver.on_reliable_bytes(bytes, c, now) {
            Ok(DriverIngestResult::ServerBye | DriverIngestResult::HandshakeRejected { .. }) => {
                close_no_reenter = true;
            }
            Ok(_) => {
                if let Some(tr) = transport.as_ref() {
                    let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
                }
            }
            Err(_) => fatal_err = true,
        });
    }
    if fatal_err {
        close_transport_local(&mut st, now, true);
    } else if close_no_reenter {
        close_transport_local(&mut st, now, false);
    }
}

fn on_wt_chunk(
    state: &Rc<BrowserSyncState>,
    gen_id: u64,
    chunk: &[u8],
) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.gen_seq != gen_id {
        return;
    }
    let mut fatal_err = false;
    let mut close_no_reenter = false;
    {
        let BrowserSyncInner {
            driver,
            deframer,
            room,
            transport,
            ..
        } = &mut *st;
        let _ = room.with_client_mut(|c| {
            let res = deframer.push_chunk(chunk, |frame_bytes| {
                if close_no_reenter {
                    return Ok(());
                }
                match driver.on_reliable_bytes(frame_bytes, c, now)? {
                    DriverIngestResult::ServerBye
                    | DriverIngestResult::HandshakeRejected { .. } => {
                        close_no_reenter = true;
                    }
                    _ => {}
                }
                Ok(())
            });
            if res.is_err() {
                fatal_err = true;
            } else if !close_no_reenter
                && let Some(tr) = transport.as_ref()
            {
                let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
            }
        });
    }
    if fatal_err {
        close_transport_local(&mut st, now, true);
    } else if close_no_reenter {
        close_transport_local(&mut st, now, false);
    }
}

fn on_wt_datagram(
    state: &Rc<BrowserSyncState>,
    gen_id: u64,
    dgram: &[u8],
) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.gen_seq != gen_id {
        return;
    }
    let BrowserSyncInner { driver, room, .. } = &mut *st;
    let _ = room.with_client_mut(|c| {
        let _ = driver.on_datagram_bytes(dgram, c, now);
    });
}

fn on_closed(state: &Rc<BrowserSyncState>, gen_id: u64) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let _guard = ShutdownDrainGuard(state);
    let Ok(mut st) = state.inner.try_borrow_mut() else {
        return;
    };
    if st.closed || st.gen_seq != gen_id {
        return;
    }
    close_transport_local(&mut st, now, true);
}

fn flush_sync_now(state: &Rc<BrowserSyncState>) {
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
    if let Some(tr) = transport.as_ref() {
        let _ = room.with_client_mut(|c| {
            let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
        });
    }
}

fn flush_tick(state: &Rc<BrowserSyncState>) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let next_connect = {
        let _guard = ShutdownDrainGuard(state);
        let Ok(mut st) = state.inner.try_borrow_mut() else {
            return;
        };
        if st.closed {
            return;
        }
        let mut reconnect_kind = None;
        let mut close_now = false;
        {
            let BrowserSyncInner {
                driver,
                room,
                transport,
                ..
            } = &mut *st;
            let _ = room.with_client_mut(|c| {
                let _ = driver.tick(c, now, |act| match act {
                    DriverAction::Connect(k) => reconnect_kind = Some(k),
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
                    DriverAction::CloseTransport => close_now = true,
                });
            });
        }
        if close_now {
            close_transport_local(&mut st, now, false);
        }
        reconnect_kind
    };
    if let Some(kind) = next_connect {
        start_transport_or_retry(state, kind, now);
    }
}

fn on_visibility(state: &Rc<BrowserSyncState>, hidden: bool) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    if hidden {
        let room_opt = state
            .inner
            .try_borrow()
            .ok()
            .filter(|st| !st.closed)
            .map(|st| st.room.clone());
        if let Some(room) = room_opt {
            room.clear_local_cursor();
        }
    }
    let next_connect = {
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
        let mut reconnect_kind = None;
        let _ = room.with_client_mut(|c| {
            let _ = driver.on_visibility_change(hidden, c, now, |act| match act {
                DriverAction::Connect(k) => reconnect_kind = Some(k),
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
                DriverAction::CloseTransport => {}
            });
        });
        reconnect_kind
    };
    if let Some(kind) = next_connect {
        start_transport_or_retry(state, kind, now);
    }
}
