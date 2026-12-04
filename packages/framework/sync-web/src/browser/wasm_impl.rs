//! Generic `wasm32-unknown-unknown` browser runtime shared by [`super::BrowserSyncClient`]
//! (`feature = "dioxus"`) and [`super::ViewBrowserSyncClient`] (`feature = "view"`).

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_sync::{Shared, SyncClient};

use super::BrowserSyncClock;
use crate::config::{ActiveTransportKind, WebSyncConfig, WebSyncError};
use crate::deframer::WireStreamDeframer;
use crate::driver::{DriverAction, DriverIngestResult, DriverPhase, WebSyncDriver};
use crate::js_transport::{
    attach_page_lifecycle, detect_wasm_capabilities, open_websocket, open_webtransport,
    start_presence_loop, LiveBrowserTransport, PageLifecycleGuard, PresenceLoopGuard,
};

#[derive(Clone, Copy)]
pub(crate) enum MappedOutboundWake {
    Sync,
    Presence,
}

pub(crate) trait BrowserRoomHandle: Clone + 'static {
    fn set_browser_clock(&self);
    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R>;
    fn clear_cursor(&self);
    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64;
}

#[cfg(feature = "dioxus")]
impl BrowserRoomHandle for nativeview_sync_dioxus::RoomHandle {
    fn set_browser_clock(&self) {
        self.set_clock(Shared::new(BrowserSyncClock::new()));
    }

    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }

    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64 {
        self.set_outbound_callback(Shared::new(move |kind| {
            let mapped = match kind {
                nativeview_sync_dioxus::OutboundWakeKind::Presence => MappedOutboundWake::Presence,
                nativeview_sync_dioxus::OutboundWakeKind::SyncDelta
                | nativeview_sync_dioxus::OutboundWakeKind::Lifecycle => MappedOutboundWake::Sync,
            };
            cb(mapped);
        }))
    }
}

#[cfg(feature = "view")]
impl BrowserRoomHandle for nativeview_sync_view::RoomHandle {
    fn set_browser_clock(&self) {
        self.set_clock(Shared::new(BrowserSyncClock::new()));
    }

    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }

    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64 {
        self.set_outbound_callback(Shared::new(move |kind| {
            let mapped = match kind {
                nativeview_sync_view::OutboundWakeKind::Presence => MappedOutboundWake::Presence,
                nativeview_sync_view::OutboundWakeKind::SyncDelta
                | nativeview_sync_view::OutboundWakeKind::Lifecycle => MappedOutboundWake::Sync,
            };
            cb(mapped);
        }))
    }
}

pub(crate) struct BrowserSyncInner<R> {
    driver: WebSyncDriver,
    deframer: WireStreamDeframer,
    room: R,
    transport: Option<LiveBrowserTransport>,
    loop_guard: Option<PresenceLoopGuard>,
    gen_seq: u64,
}

fn ensure_presence_loop_running<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) {
    let Ok(mut st) = inner.try_borrow_mut() else {
        return;
    };
    if st.loop_guard.is_some() {
        return;
    }
    let weak = Rc::downgrade(inner);
    st.loop_guard = Some(start_presence_loop(33, move || {
        if let Some(rc) = weak.upgrade() {
            flush_tick(&rc);
        }
    }));
}

pub(crate) fn connect_browser<R: BrowserRoomHandle>(
    config: WebSyncConfig,
    room: R,
) -> Result<(Rc<RefCell<BrowserSyncInner<R>>>, u64, PageLifecycleGuard), WebSyncError> {
    room.set_browser_clock();
    let caps = detect_wasm_capabilities();
    let max_frame = config.max_frame_bytes;
    let driver = WebSyncDriver::new(config, caps);
    let inner = Rc::new(RefCell::new(BrowserSyncInner {
        driver,
        deframer: WireStreamDeframer::new(max_frame),
        room: room.clone(),
        transport: None,
        loop_guard: None,
        gen_seq: 0,
    }));

    let initial_transport = inner.borrow_mut().driver.begin_connect()?;
    start_transport(&inner, initial_transport)?;

    let inner_out = Rc::clone(&inner);
    let outbound_token = room.set_mapped_outbound_cb(Rc::new(move |kind| match kind {
        MappedOutboundWake::Sync => flush_sync_now(&inner_out),
        MappedOutboundWake::Presence => flush_tick(&inner_out),
    }));

    let inner_ph = Rc::clone(&inner);
    let inner_vis = Rc::clone(&inner);
    let lifecycle = attach_page_lifecycle(
        move || shutdown_inner(&inner_ph),
        move |hidden| on_visibility(&inner_vis, hidden),
    );

    ensure_presence_loop_running(&inner);

    Ok((inner, outbound_token, lifecycle))
}

fn close_transport_local<R: BrowserRoomHandle>(
    st: &mut BrowserSyncInner<R>,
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
        let _ = room.with_sync_client_mut(|c| {
            let _ = driver.on_transport_closed(c, now_ms);
        });
    }
}

fn start_transport_or_retry<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
    kind: ActiveTransportKind,
    now_ms: u64,
) {
    if start_transport(inner, kind).is_err()
        && let Ok(mut st) = inner.try_borrow_mut()
    {
        close_transport_local(&mut st, now_ms, true);
    }
}

fn start_transport<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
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

fn on_open<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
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

fn on_ws_binary<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
    gen_id: u64,
    bytes: &[u8],
) {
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
        let _ = room.with_sync_client_mut(|c| match driver.on_reliable_bytes(bytes, c, now) {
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

fn on_wt_chunk<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
    gen_id: u64,
    chunk: &[u8],
) {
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
        let _ = room.with_sync_client_mut(|c| {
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

fn on_wt_datagram<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
    gen_id: u64,
    dgram: &[u8],
) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let Ok(mut st) = inner.try_borrow_mut() else {
        return;
    };
    if st.gen_seq != gen_id {
        return;
    }
    let BrowserSyncInner { driver, room, .. } = &mut *st;
    let _ = room.with_sync_client_mut(|c| {
        let _ = driver.on_datagram_bytes(dgram, c, now);
    });
}

fn on_closed<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>, gen_id: u64) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let Ok(mut st) = inner.try_borrow_mut() else {
        return;
    };
    if st.gen_seq != gen_id {
        return;
    }
    close_transport_local(&mut st, now, true);
}

fn flush_sync_now<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) {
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
        let _ = room.with_sync_client_mut(|c| {
            let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
        });
    }
}

fn flush_tick<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) {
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
            let _ = room.with_sync_client_mut(|c| {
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

fn on_visibility<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>, hidden: bool) {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    if hidden {
        let room_opt = inner.try_borrow().ok().map(|st| st.room.clone());
        if let Some(room) = room_opt {
            room.clear_cursor();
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
        let _ = room.with_sync_client_mut(|c| {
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

pub(crate) fn shutdown_inner<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) {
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
        let _ = room.with_sync_client_mut(|c| {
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

pub(crate) fn go_offline_inner<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
) -> bool {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let Ok(mut st) = inner.try_borrow_mut() else {
        return false;
    };
    st.loop_guard.take();
    let paused = {
        let BrowserSyncInner { driver, room, .. } = &mut *st;
        room.with_sync_client_mut(|c| driver.go_offline(c))
            .unwrap_or(false)
    };
    close_transport_local(&mut st, now, false);
    paused
}

pub(crate) fn reconnect_inner<R: BrowserRoomHandle>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
) -> Result<(), WebSyncError> {
    let now = BrowserSyncClock::new().monotonic_now_ms();
    let kind = {
        let mut st = inner
            .try_borrow_mut()
            .map_err(|_| WebSyncError::Transport("browser sync driver busy".to_owned()))?;
        let BrowserSyncInner { driver, room, .. } = &mut *st;
        room.with_sync_client_mut(|c| driver.reconnect(c, now))
            .ok_or(WebSyncError::InvalidConfig(
                "RoomHandle must wrap a SyncClient for BrowserSyncClient",
            ))??
    };
    ensure_presence_loop_running(inner);
    if let Err(err) = start_transport(inner, kind) {
        if let Ok(mut st) = inner.try_borrow_mut() {
            close_transport_local(&mut st, now, true);
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) fn phase_inner<R>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) -> DriverPhase {
    inner
        .try_borrow()
        .map(|st| st.driver.phase())
        .unwrap_or(DriverPhase::Closed)
}

pub(crate) fn is_offline_inner<R>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) -> bool {
    inner
        .try_borrow()
        .map(|st| st.driver.is_offline())
        .unwrap_or(false)
}

pub(crate) fn active_transport_inner<R>(
    inner: &Rc<RefCell<BrowserSyncInner<R>>>,
) -> Option<ActiveTransportKind> {
    inner.try_borrow().ok().and_then(|st| match st.driver.phase() {
        DriverPhase::Connecting { transport }
        | DriverPhase::Handshaking { transport }
        | DriverPhase::Ready { transport, .. } => Some(transport),
        DriverPhase::Disconnected | DriverPhase::Reconnecting { .. } | DriverPhase::Closed => None,
    })
}

pub(crate) fn request_digest_inner<R: BrowserRoomHandle>(inner: &Rc<RefCell<BrowserSyncInner<R>>>) {
    let Ok(mut st) = inner.try_borrow_mut() else {
        return;
    };
    let BrowserSyncInner {
        driver,
        room,
        transport,
        ..
    } = &mut *st;
    let _ = room.with_sync_client_mut(|c| {
        c.enqueue_digest();
        if let Some(tr) = transport.as_ref() {
            let _ = driver.drain_outbound_sync(c, |out| tr.send_reliable(out));
        }
    });
}
