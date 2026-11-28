//! [`BrowserSyncClock`] and [`BrowserSyncClient`] bridging browser `WebSocket` / `WebTransport`,
//! `pagehide` / `visibilitychange`, and rAF/`setInterval` presence ticks directly into
//! `nve-sync-dioxus`'s [`RoomHandle`].

use nve_sync_dioxus::{RoomHandle, SyncClock};

use crate::config::{BrowserCapabilities, WebSyncConfig, WebSyncError};

/// Wall-clock millisecond source for `nve-sync` / `nve-sync-dioxus`: backed by `Date.now()` on
/// `wasm32` (for HLC drift compatibility across peers) and `SystemSyncClock` on native.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserSyncClock;

impl BrowserSyncClock {
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    /// Monotonic timestamp in milliseconds (`performance.now()` on `wasm32-unknown-unknown`,
    /// monotonic `std::time::Instant` since process-first-use on native/WASI).
    #[inline]
    pub fn monotonic_now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::js_transport::mono_now_ms()
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::sync::OnceLock;
            use std::time::Instant;
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            let origin = *EPOCH.get_or_init(Instant::now);
            Instant::now().saturating_duration_since(origin).as_millis() as u64
        }
    }
}

impl SyncClock for BrowserSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::js_transport::wall_now_ms()
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            nve_sync_dioxus::SystemSyncClock.now_ms()
        }
    }
}

/// Detects available browser transport capabilities (`WebSocket` + `WebTransport` datagrams on
/// `wasm32-unknown-unknown`; `BrowserCapabilities::default()` on non-browser targets).
#[inline]
pub fn detect_browser_capabilities() -> BrowserCapabilities {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        crate::js_transport::detect_wasm_capabilities()
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        BrowserCapabilities::default()
    }
}

/// Live browser sync transport binding a [`WebSyncConfig`] and [`RoomHandle`] to `WebTransport`
/// (preferred with RFC 9221 datagrams) or binary `ArrayBuffer` `WebSocket` fallback, with clean
/// RAII `Drop` teardown of sockets, `pagehide`/`visibilitychange` listeners, outbound wake hooks,
/// and presence timers.
pub struct BrowserSyncClient {
    room: RoomHandle,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    inner: std::rc::Rc<core::cell::RefCell<wasm_impl::BrowserSyncInner>>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    outbound_token: u64,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    _lifecycle: crate::js_transport::PageLifecycleGuard,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    _loop_guard: crate::js_transport::PresenceLoopGuard,
}

impl BrowserSyncClient {
    /// Connects `room` (whose clock is automatically bound to [`BrowserSyncClock`]) to the
    /// configured WebTransport / WebSocket endpoint.
    pub fn connect(config: WebSyncConfig, room: RoomHandle) -> Result<Self, WebSyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_impl::connect_browser(config, room)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let _ = (config, room);
            Err(WebSyncError::Transport(
                "BrowserSyncClient::connect requires a wasm32-unknown-unknown browser target; use WebSyncDriver or RoomDriverAdapter on native".to_owned(),
            ))
        }
    }

    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    /// Gracefully closes the browser session, flushing `LeaveRoom` + `PresenceOp::PeerLeft` + `Bye`.
    pub fn close(&self) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_impl::shutdown_inner(&self.inner);
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Drop for BrowserSyncClient {
    fn drop(&mut self) {
        self.room.clear_outbound_callback(self.outbound_token);
        wasm_impl::shutdown_inner(&self.inner);
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod wasm_impl {
    use core::cell::RefCell;
    use std::rc::Rc;

    use nve_sync::Shared;
    use nve_sync_dioxus::{OutboundWakeKind, RoomHandle};

    use super::{BrowserSyncClient, BrowserSyncClock};
    use crate::config::{ActiveTransportKind, WebSyncConfig, WebSyncError};
    use crate::deframer::WireStreamDeframer;
    use crate::driver::{DriverAction, DriverIngestResult, WebSyncDriver};
    use crate::js_transport::{
        attach_page_lifecycle, detect_wasm_capabilities, open_websocket, open_webtransport,
        start_presence_loop, LiveBrowserTransport,
    };

    pub(crate) struct BrowserSyncInner {
        driver: WebSyncDriver,
        deframer: WireStreamDeframer,
        room: RoomHandle,
        transport: Option<LiveBrowserTransport>,
        gen_seq: u64,
    }

    pub(crate) fn connect_browser(
        config: WebSyncConfig,
        room: RoomHandle,
    ) -> Result<BrowserSyncClient, WebSyncError> {
        room.set_clock(Shared::new(BrowserSyncClock::new()));
        let caps = detect_wasm_capabilities();
        let max_frame = config.max_frame_bytes;
        let driver = WebSyncDriver::new(config, caps);
        let inner = Rc::new(RefCell::new(BrowserSyncInner {
            driver,
            deframer: WireStreamDeframer::new(max_frame),
            room: room.clone(),
            transport: None,
            gen_seq: 0,
        }));

        let initial_transport = inner.borrow_mut().driver.begin_connect()?;
        start_transport(&inner, initial_transport)?;

        let inner_out = Rc::clone(&inner);
        let outbound_token = room.set_outbound_callback(Shared::new(move |kind: OutboundWakeKind| {
            match kind {
                OutboundWakeKind::SyncDelta | OutboundWakeKind::Lifecycle => {
                    flush_sync_now(&inner_out);
                }
                OutboundWakeKind::Presence => {
                    flush_tick(&inner_out);
                }
            }
        }));

        let inner_ph = Rc::clone(&inner);
        let inner_vis = Rc::clone(&inner);
        let lifecycle = attach_page_lifecycle(
            move || shutdown_inner(&inner_ph),
            move |hidden| on_visibility(&inner_vis, hidden),
        );

        let inner_tick = Rc::clone(&inner);
        let loop_guard = start_presence_loop(33, move || flush_tick(&inner_tick));

        Ok(BrowserSyncClient {
            room,
            inner,
            outbound_token,
            _lifecycle: lifecycle,
            _loop_guard: loop_guard,
        })
    }

    fn close_transport_local(st: &mut BrowserSyncInner, now_ms: u64, notify_driver_closed: bool) {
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
        inner: &Rc<RefCell<BrowserSyncInner>>,
        kind: ActiveTransportKind,
        now_ms: u64,
    ) {
        if start_transport(inner, kind).is_err()
            && let Ok(mut st) = inner.try_borrow_mut()
        {
            close_transport_local(&mut st, now_ms, true);
        }
    }

    fn start_transport(
        inner: &Rc<RefCell<BrowserSyncInner>>,
        kind: ActiveTransportKind,
    ) -> Result<(), WebSyncError> {
        let (gen_id, ws_url, wt_url, cert_hash) = {
            let mut st = inner.borrow_mut();
            st.gen_seq = st.gen_seq.wrapping_add(1);
            st.deframer.reset();
            if let Some(old) = st.transport.take() {
                old.close();
            }
            (
                st.gen_seq,
                st.driver.config().ws_url.clone(),
                st.driver.config().webtransport_url.clone(),
                st.driver.config().cert_hash,
            )
        };

        let live = match kind {
            ActiveTransportKind::WebSocket => {
                let i_open = Rc::clone(inner);
                let i_bin = Rc::clone(inner);
                let i_close = Rc::clone(inner);
                let ws = open_websocket(
                    &ws_url,
                    move || on_open(&i_open, gen_id, ActiveTransportKind::WebSocket, false),
                    move |bytes| on_ws_binary(&i_bin, gen_id, &bytes),
                    move || on_closed(&i_close, gen_id),
                )?;
                LiveBrowserTransport::Ws(ws)
            }
            ActiveTransportKind::WebTransport => {
                let url = wt_url.unwrap_or(ws_url);
                let i_open = Rc::clone(inner);
                let i_chunk = Rc::clone(inner);
                let i_dgram = Rc::clone(inner);
                let i_close = Rc::clone(inner);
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

        inner.borrow_mut().transport = Some(live);
        Ok(())
    }

    fn on_open(
        inner: &Rc<RefCell<BrowserSyncInner>>,
        gen_id: u64,
        kind: ActiveTransportKind,
        has_dgrams: bool,
    ) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
        if st.gen_seq != gen_id {
            return;
        }
        match st
            .driver
            .on_transport_open_with_datagrams(kind, has_dgrams, now)
        {
            Ok(hello) => {
                if let Some(ref tr) = st.transport {
                    tr.send_reliable(&hello);
                }
            }
            Err(_) => close_transport_local(&mut st, now, true),
        }
    }

    fn on_ws_binary(inner: &Rc<RefCell<BrowserSyncInner>>, gen_id: u64, bytes: &[u8]) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
        if st.gen_seq != gen_id {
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
                Ok(
                    DriverIngestResult::ServerBye
                    | DriverIngestResult::HandshakeRejected { .. },
                ) => {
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

    fn on_wt_chunk(inner: &Rc<RefCell<BrowserSyncInner>>, gen_id: u64, chunk: &[u8]) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
        if st.gen_seq != gen_id {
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

    fn on_wt_datagram(inner: &Rc<RefCell<BrowserSyncInner>>, gen_id: u64, dgram: &[u8]) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
        if st.gen_seq != gen_id {
            return;
        }
        let BrowserSyncInner { driver, room, .. } = &mut *st;
        let _ = room.with_client_mut(|c| {
            let _ = driver.on_datagram_bytes(dgram, c, now);
        });
    }

    fn on_closed(inner: &Rc<RefCell<BrowserSyncInner>>, gen_id: u64) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
        if st.gen_seq != gen_id {
            return;
        }
        close_transport_local(&mut st, now, true);
    }

    fn flush_sync_now(inner: &Rc<RefCell<BrowserSyncInner>>) {
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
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

    fn flush_tick(inner: &Rc<RefCell<BrowserSyncInner>>) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let next_connect = {
            let Ok(mut st) = inner.try_borrow_mut() else {
                return;
            };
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
            start_transport_or_retry(inner, kind, now);
        }
    }

    fn on_visibility(inner: &Rc<RefCell<BrowserSyncInner>>, hidden: bool) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        if hidden {
            let room_opt = inner.try_borrow().ok().map(|st| st.room.clone());
            if let Some(room) = room_opt {
                room.clear_local_cursor();
            }
        }
        let next_connect = {
            let Ok(mut st) = inner.try_borrow_mut() else {
                return;
            };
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
            start_transport_or_retry(inner, kind, now);
        }
    }

    pub(crate) fn shutdown_inner(inner: &Rc<RefCell<BrowserSyncInner>>) {
        let now = BrowserSyncClock::new().monotonic_now_ms();
        let Ok(mut st) = inner.try_borrow_mut() else {
            return;
        };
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
        close_transport_local(&mut st, now, false);
    }
}
