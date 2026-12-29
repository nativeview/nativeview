//! Single-thread Tokio reconnecting wire client with bounded channels, monotonic session tagging,
//! terminal auth rejection, exponential backoff (`100ms..=5s`), and synchronized wake callbacks.
//!
//! Embedded directly inside `packages/core/runtime` (and reused by `hosts/skia-shell`) so every
//! native host shares one client transport without multi-thread Tokio pools or duplicated loops.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver};
use nativeview_wire_core::{NvWireFrame, NvWireKind, NvWireMetrics, NvWireTransportKind, NvWireUri};
use tokio::sync::mpsc;

use super::loop_task::{activate_session, reconnect_loop, OutboundCmd};
use super::state::{SharedState, RECONNECT_INBOUND_CAP, RECONNECT_OUTBOUND_CAP};
pub use super::types::{ReconnectConfig, WireInboundItem, WireWakeCallback};
use crate::rpc_lane::{RpcLane, RpcLaneSender, RpcOutbound, RPC_OUTBOUND_CAP};
use crate::{NvWireClient, NvWireClientConfig, NvWireTransportError};

/// Auto-reconnecting `nativeview-wire` client driven by ONE dedicated Tokio `current_thread` runtime.
pub struct ReconnectingWireClient {
    shared: Arc<SharedState>,
    inbound_rx: Receiver<WireInboundItem>,
    outbound_tx: Option<mpsc::Sender<OutboundCmd>>,
    rpc_out_tx: Option<mpsc::Sender<RpcOutbound>>,
    runtime_handle: tokio::runtime::Handle,
    worker: Option<JoinHandle<()>>,
}

impl ReconnectingWireClient {
    /// Spawns a non-blocking reconnecting client on a single dedicated `current_thread` Tokio
    /// runtime thread. Connects immediately and reconnects with exponential backoff on drops.
    pub fn spawn(
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, NvWireTransportError> {
        Self::spawn_with_connected_flag(
            uri,
            client_cfg,
            reconnect_cfg,
            wake,
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// Same as [`Self::spawn`], storing live connection state in a caller-owned `Arc<AtomicBool>`.
    pub fn spawn_with_connected_flag(
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
        connected_flag: Arc<AtomicBool>,
    ) -> Result<Self, NvWireTransportError> {
        Self::start_worker(uri, client_cfg, reconnect_cfg, wake, connected_flag, false)
    }

    /// Connects synchronously for the first handshake (propagating immediate auth/connect errors),
    /// then continues driving the live session and automatic exponential-backoff reconnects on one
    /// dedicated `current_thread` Tokio runtime thread.
    pub fn connect_sync(
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, NvWireTransportError> {
        Self::start_worker(
            uri,
            client_cfg,
            reconnect_cfg,
            wake,
            Arc::new(AtomicBool::new(false)),
            true,
        )
    }

    fn start_worker(
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
        connected_flag: Arc<AtomicBool>,
        wait_initial: bool,
    ) -> Result<Self, NvWireTransportError> {
        let shared = Arc::new(SharedState::new(wake, connected_flag));
        let (inbound_tx, inbound_rx) = bounded(RECONNECT_INBOUND_CAP);
        let inbound_drain = inbound_rx.clone();
        let (outbound_tx, outbound_rx) = mpsc::channel(RECONNECT_OUTBOUND_CAP);
        let (rpc_out_tx, rpc_out_rx) = mpsc::channel(RPC_OUTBOUND_CAP);
        let (rt_tx, rt_rx) = bounded::<Result<tokio::runtime::Handle, NvWireTransportError>>(1);
        let (init_tx, init_rx) = if wait_initial {
            let (tx, rx) = bounded::<Result<(), NvWireTransportError>>(1);
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };

        let w_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("nv-wire-client".to_owned())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => {
                        let _ = rt_tx.send(Ok(rt.handle().clone()));
                        rt
                    }
                    Err(e) => {
                        let err = NvWireTransportError::Io(e.to_string());
                        let _ = rt_tx.send(Err(err.clone()));
                        if let Some(tx) = init_tx {
                            let _ = tx.send(Err(err));
                        }
                        return;
                    }
                };
                rt.block_on(async move {
                    let initial = if let Some(tx) = init_tx {
                        match NvWireClient::connect_uri_async(&uri, &client_cfg).await {
                            Ok(client) => {
                                let rpc_rx = client.take_rpc_events();
                                let sid = activate_session(
                                    &client,
                                    false,
                                    &w_shared,
                                    &inbound_tx,
                                    &inbound_drain,
                                )
                                .await;
                                let _ = tx.send(Ok(()));
                                Some((client, sid, rpc_rx))
                            }
                            Err(e) => {
                                w_shared.set_last_error(Some(e.to_string()));
                                if matches!(e, NvWireTransportError::Auth(_)) {
                                    w_shared.auth_rejections.fetch_add(1, Ordering::Release);
                                }
                                w_shared.close_rpc_lane();
                                let _ = tx.send(Err(e));
                                return;
                            }
                        }
                    } else {
                        None
                    };
                    reconnect_loop(
                        initial,
                        uri,
                        client_cfg,
                        reconnect_cfg,
                        w_shared,
                        inbound_tx,
                        inbound_drain,
                        outbound_rx,
                        rpc_out_rx,
                    )
                    .await;
                });
                // Never stall `handle.join()` on in-flight blocking DNS lookup tasks.
                rt.shutdown_background();
            })
            .map_err(|e| NvWireTransportError::Io(format!("spawn wire worker failed: {e}")))?;

        let runtime_handle = match rt_rx.recv() {
            Ok(Ok(handle)) => handle,
            Ok(Err(e)) => {
                let _ = worker.join();
                return Err(e);
            }
            Err(_) => {
                let _ = worker.join();
                return Err(NvWireTransportError::Io(
                    "wire worker exited before runtime initialized".to_owned(),
                ));
            }
        };

        if let Some(init_rx) = init_rx {
            match init_rx.recv() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    let _ = worker.join();
                    return Err(e);
                }
                Err(_) => {
                    let _ = worker.join();
                    return Err(NvWireTransportError::Io(
                        "wire worker exited before handshake completed".to_owned(),
                    ));
                }
            }
        }

        Ok(Self {
            shared,
            inbound_rx,
            outbound_tx: Some(outbound_tx),
            rpc_out_tx: Some(rpc_out_tx),
            runtime_handle,
            worker: Some(worker),
        })
    }

    /// Returns `true` while an active transport connection is established.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.shared.connected.load(Ordering::Acquire)
    }

    /// `true` when the active connection negotiated dedicated QUIC / WebTransport stream 1 for
    /// `Rpc | Push` frames.
    #[inline]
    pub fn has_dedicated_rpc_stream(&self) -> bool {
        self.shared.dedicated_rpc_stream.load(Ordering::Acquire)
    }

    /// Installs (once) and returns this client's lossless `Rpc | Push` lane across reconnects.
    ///
    /// If already connected, the first event is `Connected { epoch }` for the active epoch.
    pub fn take_rpc_lane(&self) -> Option<RpcLane> {
        let tx = self.rpc_out_tx.clone()?;
        let (events, initial_epoch) = self.shared.install_rpc_lane()?;
        Some(RpcLane {
            sender: RpcLaneSender::session(tx),
            events,
            initial_epoch,
            runtime: self.runtime_handle.clone(),
        })
    }

    /// Shared lock-free connection status flag (cross-thread safe for C ABI `pair_is_connected`).
    #[inline]
    pub fn connected_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shared.connected)
    }

    /// Returns the transport kind negotiated by the active connection.
    #[inline]
    pub fn transport_kind(&self) -> NvWireTransportKind {
        NvWireTransportKind::from_u8(self.shared.transport.load(Ordering::Acquire))
    }

    /// Protocol `HelloAck.session_id` assigned by the server (`0` before first handshake).
    #[inline]
    pub fn session_id(&self) -> u32 {
        self.shared.server_session_id.load(Ordering::Acquire)
    }

    /// Monotonic client-local connection epoch (`0` when disconnected, `1, 2, ...` when connected).
    #[inline]
    pub fn active_session_id(&self) -> u64 {
        self.shared.active_session_id.load(Ordering::Acquire)
    }

    /// Returns the total number of reconnect attempts completed since startup.
    #[inline]
    pub fn reconnect_count(&self) -> u64 {
        self.shared.reconnect_count.load(Ordering::Acquire)
    }

    /// Returns the total number of terminal authentication rejections observed.
    #[inline]
    pub fn auth_rejections(&self) -> u64 {
        self.shared.auth_rejections.load(Ordering::Acquire)
    }

    /// Returns the number of outbound frames dropped due to disconnect or backpressure.
    #[inline]
    pub fn dropped_outbound(&self) -> u64 {
        self.shared.dropped_outbound.load(Ordering::Acquire)
    }

    /// Returns the cumulative number of inbound frames dropped across queue overflows.
    #[inline]
    pub fn dropped_inbound(&self) -> u64 {
        // Load `cur` BEFORE `base` to pair with `checkpoint_metrics` (`base += cur` then `cur = 0`).
        let cur = self
            .shared
            .cur_client_dropped_inbound
            .load(Ordering::Acquire);
        let base = self
            .shared
            .base_client_dropped_inbound
            .load(Ordering::Acquire);
        self.shared
            .dropped_inbound
            .load(Ordering::Acquire)
            .saturating_add(base)
            .saturating_add(cur)
    }

    /// Returns the most recent connection or handshake error message, if any.
    pub fn last_error(&self) -> Option<String> {
        self.shared
            .last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns cumulative transport metrics aggregated across reconnects.
    #[inline]
    pub fn metrics(&self) -> NvWireMetrics {
        *self.shared.metrics.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the number of inbound items currently buffered in the receiver queue.
    #[inline]
    pub fn pending_items(&self) -> usize {
        self.inbound_rx.len()
    }

    /// Non-blocking pop of the next [`WireInboundItem`], if any.
    #[inline]
    pub fn try_recv_item(&self) -> Option<WireInboundItem> {
        self.inbound_rx.try_recv().ok()
    }

    /// Blocks up to `timeout` waiting for the next [`WireInboundItem`].
    #[inline]
    pub fn recv_item_timeout(&self, timeout: Duration) -> Option<WireInboundItem> {
        self.inbound_rx.recv_timeout(timeout).ok()
    }

    /// Non-blocking pop of the next [`NvWireFrame`], skipping lifecycle/overflow markers.
    pub fn try_recv_frame(&self) -> Option<NvWireFrame> {
        while let Ok(item) = self.inbound_rx.try_recv() {
            if let WireInboundItem::Frame { frame, .. } = item {
                return Some(frame);
            }
        }
        None
    }

    /// Blocks up to `timeout` waiting for the next [`NvWireFrame`].
    pub fn recv_frame_timeout(&self, timeout: Duration) -> Option<NvWireFrame> {
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            match self.inbound_rx.recv_timeout(deadline - now) {
                Ok(WireInboundItem::Frame { frame, .. }) => return Some(frame),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    }

    fn try_enqueue_outbound(
        &self,
        count_drop: bool,
        make_cmd: impl FnOnce(u64) -> OutboundCmd,
    ) -> Result<(), NvWireTransportError> {
        let sid = self.shared.active_session_id.load(Ordering::Acquire);
        if sid == 0 || !self.is_connected() {
            if count_drop {
                self.shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
            }
            return Err(NvWireTransportError::Io(
                "wire client not connected".to_owned(),
            ));
        }
        let Some(tx) = self.outbound_tx.as_ref() else {
            if count_drop {
                self.shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
            }
            return Err(NvWireTransportError::Io("wire client shut down".to_owned()));
        };
        tx.try_send(make_cmd(sid)).map_err(|e| {
            if count_drop {
                self.shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
            }
            match e {
                mpsc::error::TrySendError::Full(_) => {
                    NvWireTransportError::Backpressure("wire client outbound queue full".to_owned())
                }
                mpsc::error::TrySendError::Closed(_) => {
                    NvWireTransportError::Io("wire worker channel closed".to_owned())
                }
            }
        })
    }

    fn alloc_event_seq(&self) -> u32 {
        loop {
            let seq = self.shared.next_event_seq.fetch_add(1, Ordering::Relaxed);
            if seq != 0 {
                return seq;
            }
        }
    }

    /// Queues an upstream `EventBatch`, returning the `(session_id, event_sequence)` pair used
    /// on the wire so callers can correlate server [`nativeview_wire_core::NvWireKind::DispatchOutcome`] replies.
    pub fn send_events_tracked(
        &self,
        event_ring_bytes: impl Into<Vec<u8>>,
    ) -> Result<(u64, u32), NvWireTransportError> {
        let sequence = self.alloc_event_seq();
        let mut out_sid = 0u64;
        self.try_enqueue_outbound(true, |session_id| {
            out_sid = session_id;
            OutboundCmd::Events {
                session_id,
                sequence,
                bytes: event_ring_bytes.into(),
            }
        })?;
        Ok((out_sid, sequence))
    }

    /// Queues an upstream `EventBatch`, reliable frame, unreliable datagram, or `KeyframeRequest`.
    pub fn send_events(&self, event_ring_bytes: impl Into<Vec<u8>>) -> Result<(), NvWireTransportError> { self.send_events_tracked(event_ring_bytes).map(|_| ()) }
    /// Queues a reliable [`NvWireFrame`] onto the active session.
    pub fn send_frame(&self, frame: NvWireFrame) -> Result<(), NvWireTransportError> { self.try_enqueue_outbound(true, |session_id| OutboundCmd::Frame { session_id, frame }) }
    /// Queues an upstream [`nativeview_wire_core::NvWireKind::HostEvents`] frame (the window
    /// state batch the client's rendering host reported) onto the active session.
    pub fn send_host_events(&self, host_event_batch: &[u8]) -> Result<(), NvWireTransportError> {
        self.send_frame(NvWireFrame::new(NvWireKind::HostEvents, 0, host_event_batch.to_vec()))
    }
    /// Queues an unreliable RFC 9221 datagram [`NvWireFrame`] onto the active session.
    pub fn send_datagram(&self, frame: NvWireFrame) -> Result<(), NvWireTransportError> { self.try_enqueue_outbound(true, |session_id| OutboundCmd::Datagram { session_id, frame }) }
    /// Queues an explicit `KeyframeRequest` on the active session.
    pub fn request_keyframe(&self) -> Result<(), NvWireTransportError> { self.try_enqueue_outbound(false, |session_id| OutboundCmd::RequestKeyframe { session_id }) }
    /// Records a coalesced, lock-free `FrameAck` for `session_id` (0 allocs, never dropped).
    pub fn send_frame_ack(&self, session_id: u64, acked_sequence: u32, status: u8) { self.shared.frame_ack.record(session_id, acked_sequence, status); }

    /// Installs or clears the wake callback, firing immediately if items or auth errors are pending.
    pub fn set_wake_callback(&self, cb: Option<WireWakeCallback>) {
        let (old, should_fire) = {
            let mut guard = self.shared.wake.write().unwrap_or_else(|e| e.into_inner());
            let old = std::mem::replace(&mut *guard, cb);
            let pending = guard.is_some() && (!self.inbound_rx.is_empty() || self.shared.auth_rejections.load(Ordering::Acquire) > 0);
            (old, pending)
        };
        drop(old);
        if should_fire { self.shared.fire_wake(); }
    }

    /// Flushes already-queued outbound frames in FIFO order, closes gracefully, and joins worker.
    pub fn flush_and_shutdown(&mut self) {
        self.set_wake_callback(None);
        let flush_queued = self.try_enqueue_outbound(false, |_| OutboundCmd::FlushAndClose).is_ok();
        self.outbound_tx.take();
        self.rpc_out_tx.take();
        if !flush_queued {
            self.shared.stop.store(true, Ordering::Release);
            self.shared.stop_notify.notify_waiters();
        }
        self.finish_shutdown(true);
    }

    /// Signals the worker thread to stop and detaches it without blocking the caller thread.
    pub fn shutdown(&mut self) { self.shutdown_inner(false); }

    /// Stops the worker thread immediately and blocks until the worker thread exits.
    pub fn shutdown_and_join(&mut self) { self.shutdown_inner(true); }

    fn shutdown_inner(&mut self, join: bool) {
        self.set_wake_callback(None);
        self.shared.stop.store(true, Ordering::Release);
        self.shared.stop_notify.notify_waiters();
        self.outbound_tx.take();
        self.rpc_out_tx.take();
        self.finish_shutdown(join);
    }

    fn finish_shutdown(&mut self, join: bool) {
        if let Some(handle) = self.worker.take() && join { let _ = handle.join(); }
        self.shared.active_session_id.store(0, Ordering::Release);
        self.shared.connected.store(false, Ordering::Release);
        self.shared.dedicated_rpc_stream.store(false, Ordering::Release);
    }
}
impl Drop for ReconnectingWireClient { fn drop(&mut self) { self.shutdown(); } }
