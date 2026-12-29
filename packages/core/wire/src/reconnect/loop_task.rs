//! Worker event loop, fair session pump, bounded inbound overflow handling, lossless `Rpc | Push`
//! lane bridging across reconnect epochs, and stop-aware backoff sleep for
//! [`crate::ReconnectingWireClient`].

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError};
use nativeview_wire_core::{NvWireFrame, NvWireKind, NvWireUri};
use tokio::sync::mpsc;

use crate::client::inbound::ClientInboundEvent;
use super::state::SharedState;
use super::types::{ReconnectConfig, WireInboundItem};
use crate::rpc_lane::{RpcLaneEvent, RpcOutbound};
use crate::{NvWireClient, NvWireClientConfig, NvWireTransportError};

const GRACEFUL_CLOSE_TIMEOUT: Duration = Duration::from_millis(150);

pub(crate) enum OutboundCmd {
    Events { session_id: u64, sequence: u32, bytes: Vec<u8> },
    Frame { session_id: u64, frame: NvWireFrame },
    Datagram { session_id: u64, frame: NvWireFrame },
    RequestKeyframe { session_id: u64 },
    /// FIFO sentinel queued by `ReconnectingWireClient::flush_and_shutdown`: drains all earlier
    /// outbound frames in order, then ends the session and lets `close_graceful` flush `Bye`.
    FlushAndClose,
}

/// Sleeps for `wait` unless `shared.stop` fires first. Returns `true` if stopped.
async fn sleep_or_stop(shared: &SharedState, wait: Duration) -> bool {
    let stop_fut = shared.stop_notify.notified();
    tokio::pin!(stop_fut);
    stop_fut.as_mut().enable();
    if shared.stop.load(Ordering::Acquire) {
        return true;
    }
    tokio::select! {
        biased;
        _ = &mut stop_fut => true,
        _ = tokio::time::sleep(wait) => shared.stop.load(Ordering::Acquire),
    }
}

/// Pushes an item into the bounded inbound queue. On `Full`, drains stale items, emits
/// [`WireInboundItem::Overflowed`], and preserves `SessionStarted` or `SceneKeyframe` items.
/// Returns `false` if the receiver side was disconnected.
fn push_inbound_item(
    tx: &Sender<WireInboundItem>,
    drain_rx: &Receiver<WireInboundItem>,
    item: WireInboundItem,
    session_id: u64,
    shared: &SharedState,
) -> bool {
    match tx.try_send(item) {
        Ok(()) => true,
        Err(TrySendError::Disconnected(_)) => false,
        Err(TrySendError::Full(full_item)) => {
            let mut dropped = 0u64;
            while drain_rx.try_recv().is_ok() {
                dropped += 1;
            }
            let _ = tx.try_send(WireInboundItem::Overflowed { session_id });
            let keep = match &full_item {
                WireInboundItem::SessionStarted { .. } => true,
                WireInboundItem::Frame { frame, .. } => {
                    frame.kind == NvWireKind::SceneKeyframe
                }
                WireInboundItem::Overflowed { .. } => false,
            };
            if keep {
                if tx.try_send(full_item).is_err() {
                    dropped += 1;
                }
            } else {
                dropped += 1;
            }
            shared.dropped_inbound.fetch_add(dropped, Ordering::Relaxed);
            true
        }
    }
}

fn push_inbound_overflow(
    tx: &Sender<WireInboundItem>,
    drain_rx: &Receiver<WireInboundItem>,
    session_id: u64,
    shared: &SharedState,
) -> bool {
    let mut dropped = 0u64;
    while drain_rx.try_recv().is_ok() {
        dropped += 1;
    }
    shared.dropped_inbound.fetch_add(dropped, Ordering::Relaxed);
    !matches!(
        tx.try_send(WireInboundItem::Overflowed { session_id }),
        Err(TrySendError::Disconnected(_))
    )
}

pub(crate) async fn activate_session(
    client: &NvWireClient,
    reconnected: bool,
    shared: &SharedState,
    inbound_tx: &Sender<WireInboundItem>,
    inbound_drain: &Receiver<WireInboundItem>,
) -> u64 {
    if shared.stop.load(Ordering::Acquire) {
        return 0;
    }
    let sid = shared.next_session_seq.fetch_add(1, Ordering::AcqRel);
    shared.set_last_error(None);
    shared
        .transport
        .store(client.transport_kind() as u8, Ordering::Release);
    shared
        .server_session_id
        .store(client.session_id(), Ordering::Release);
    shared
        .dedicated_rpc_stream
        .store(client.has_dedicated_rpc_stream(), Ordering::Release);
    shared.active_session_id.store(sid, Ordering::Release);
    shared.connected.store(true, Ordering::Release);
    if reconnected {
        shared.reconnect_count.fetch_add(1, Ordering::Release);
        let _ = client.request_keyframe_reconnect_init();
    }
    let _ = push_inbound_item(
        inbound_tx,
        inbound_drain,
        WireInboundItem::SessionStarted {
            session_id: sid,
            reconnected,
        },
        sid,
        shared,
    );
    if let Some(tx) = shared.begin_rpc_epoch(sid) {
        send_rpc_event_or_stop(shared, &tx, RpcLaneEvent::Connected { epoch: sid }).await;
    }
    shared.update_metrics_from(client);
    shared.fire_wake();
    sid
}

async fn send_rpc_event_or_stop(
    shared: &SharedState,
    tx: &mpsc::Sender<RpcLaneEvent>,
    event: RpcLaneEvent,
) {
    let stop_fut = shared.stop_notify.notified();
    tokio::pin!(stop_fut);
    stop_fut.as_mut().enable();
    if shared.stop.load(Ordering::Acquire) {
        let _ = tx.try_send(event);
        return;
    }
    tokio::select! {
        biased;
        _ = &mut stop_fut => {}
        _ = tx.send(event) => {}
    }
}

pub(crate) type InitialSession = (NvWireClient, u64, Option<mpsc::Receiver<RpcLaneEvent>>);

#[allow(clippy::too_many_arguments)]
pub(crate) async fn reconnect_loop(
    mut initial: Option<InitialSession>,
    uri: NvWireUri,
    client_cfg: NvWireClientConfig,
    reconnect_cfg: ReconnectConfig,
    shared: Arc<SharedState>,
    inbound_tx: Sender<WireInboundItem>,
    inbound_drain: Receiver<WireInboundItem>,
    mut outbound_rx: mpsc::Receiver<OutboundCmd>,
    mut rpc_out_rx: mpsc::Receiver<RpcOutbound>,
) {
    let initial_backoff = reconnect_cfg.initial_backoff.max(Duration::from_millis(10));
    let max_backoff = reconnect_cfg.max_backoff.max(initial_backoff);
    let mut backoff = initial_backoff;
    let mut had_prior_session = initial.is_some();

    loop {
        if shared.stop.load(Ordering::Acquire) {
            break;
        }

        let (client, session_id, client_rpc_rx) = if let Some(triple) = initial.take() {
            triple
        } else {
            let stop_fut = shared.stop_notify.notified();
            tokio::pin!(stop_fut);
            stop_fut.as_mut().enable();
            if shared.stop.load(Ordering::Acquire) {
                break;
            }
            let conn_res = tokio::select! {
                biased;
                _ = &mut stop_fut => break,
                res = NvWireClient::connect_uri_async(&uri, &client_cfg) => res,
            };
            match conn_res {
                Ok(c) => {
                    backoff = initial_backoff;
                    // Install the inner client's RPC receiver BEFORE emitting `Connected` so
                    // replies to immediately-sent `PushOp::Sync` / RPC frames cannot race ahead.
                    let rpc_rx = c.take_rpc_events();
                    let sid = activate_session(
                        &c,
                        had_prior_session,
                        &shared,
                        &inbound_tx,
                        &inbound_drain,
                    )
                    .await;
                    had_prior_session = true;
                    (c, sid, rpc_rx)
                }
                Err(NvWireTransportError::Auth(msg)) => {
                    // Server authentication / schema rejection is terminal; do not spin forever.
                    shared.set_last_error(Some(msg));
                    shared.auth_rejections.fetch_add(1, Ordering::Release);
                    shared.active_session_id.store(0, Ordering::Release);
                    shared.connected.store(false, Ordering::Release);
                    shared
                        .dedicated_rpc_stream
                        .store(false, Ordering::Release);
                    shared.fire_wake();
                    break;
                }
                Err(err) => {
                    shared.set_last_error(Some(err.to_string()));
                    shared.active_session_id.store(0, Ordering::Release);
                    shared.connected.store(false, Ordering::Release);
                    shared
                        .dedicated_rpc_stream
                        .store(false, Ordering::Release);
                    let wait = backoff;
                    backoff = backoff.saturating_mul(2).min(max_backoff);
                    if sleep_or_stop(&shared, wait).await {
                        break;
                    }
                    continue;
                }
            }
        };

        let stopped = drive_session(
            &client,
            session_id,
            client_rpc_rx,
            &shared,
            &inbound_tx,
            &inbound_drain,
            &mut outbound_rx,
            &mut rpc_out_rx,
        )
        .await;

        shared.update_metrics_from(&client);
        shared.checkpoint_metrics();
        shared.active_session_id.store(0, Ordering::Release);
        shared.connected.store(false, Ordering::Release);
        shared
            .dedicated_rpc_stream
            .store(false, Ordering::Release);
        if let Some(tx) = shared.end_rpc_epoch() {
            send_rpc_event_or_stop(&shared, &tx, RpcLaneEvent::Disconnected { epoch: session_id })
                .await;
        }
        client.close_graceful(GRACEFUL_CLOSE_TIMEOUT).await;
        drain_stale_outbound(&mut outbound_rx, &shared);
        drain_stale_rpc_outbound(&mut rpc_out_rx, session_id);

        if stopped || shared.stop.load(Ordering::Acquire) || outbound_rx.is_closed() {
            break;
        }
        shared.fire_wake();

        let wait = backoff;
        backoff = backoff.saturating_mul(2).min(max_backoff);
        if sleep_or_stop(&shared, wait).await {
            break;
        }
    }

    shared.active_session_id.store(0, Ordering::Release);
    shared.connected.store(false, Ordering::Release);
    shared
        .dedicated_rpc_stream
        .store(false, Ordering::Release);
    shared.close_rpc_lane();
}

async fn recv_opt<T>(rx: Option<&mut mpsc::Receiver<T>>) -> Option<T> {
    match rx {
        Some(ch) => ch.recv().await,
        None => std::future::pending().await,
    }
}

/// Drains any buffered `Rpc | Push` frames already queued in `client_rpc_rx` before ending the
/// session on clean close / stream error so final replies/pushes are never dropped by unbiased
/// `select!` branch ordering. Returns `true` if interrupted by shutdown.
async fn drain_buffered_client_rpc(
    client: &NvWireClient,
    client_rpc_rx: &mut Option<mpsc::Receiver<RpcLaneEvent>>,
    shared: &SharedState,
) -> bool {
    let Some(rx) = client_rpc_rx.as_mut() else {
        return false;
    };
    while let Ok(ev) = rx.try_recv() {
        match ev {
            RpcLaneEvent::Frame(frame) => {
                if let Some(tx) = shared.rpc_lane_tx() {
                    if shared.stop.load(Ordering::Acquire) {
                        return true;
                    }
                    send_rpc_event_or_stop(shared, &tx, RpcLaneEvent::Frame(frame)).await;
                    if shared.stop.load(Ordering::Acquire) {
                        return true;
                    }
                }
                shared.update_metrics_from(client);
            }
            RpcLaneEvent::Connected { .. } => {}
            RpcLaneEvent::Disconnected { .. } => break,
        }
    }
    false
}

/// Drives one active session fairly across inbound frames, lossless `Rpc | Push` frames,
/// outbound events, and shutdown. Returns `true` when stopped by shutdown/receiver drop (as
/// opposed to transport disconnect).
#[allow(clippy::too_many_arguments)]
async fn drive_session(
    client: &NvWireClient,
    session_id: u64,
    mut client_rpc_rx: Option<mpsc::Receiver<RpcLaneEvent>>,
    shared: &SharedState,
    inbound_tx: &Sender<WireInboundItem>,
    inbound_drain: &Receiver<WireInboundItem>,
    outbound_rx: &mut mpsc::Receiver<OutboundCmd>,
    rpc_out_rx: &mut mpsc::Receiver<RpcOutbound>,
) -> bool {
    let mut rpc_out_rx = Some(rpc_out_rx);
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return true;
        }
        let stop_fut = shared.stop_notify.notified();
        tokio::pin!(stop_fut);
        stop_fut.as_mut().enable();
        if shared.stop.load(Ordering::Acquire) {
            return true;
        }
        // Fair (non-biased) select between inbound, outbound, and RPC lane so sustained traffic
        // on one direction cannot starve the others or disconnect detection.
        tokio::select! {
            _ = &mut stop_fut => return true,
            rpc_ev = recv_opt(client_rpc_rx.as_mut()) => {
                match rpc_ev {
                    Some(RpcLaneEvent::Frame(frame)) => {
                        if let Some(tx) = shared.rpc_lane_tx() {
                            tokio::select! {
                                biased;
                                _ = &mut stop_fut => return true,
                                _ = tx.send(RpcLaneEvent::Frame(frame)) => {}
                            }
                        }
                        shared.update_metrics_from(client);
                    }
                    Some(RpcLaneEvent::Connected { .. }) => {}
                    Some(RpcLaneEvent::Disconnected { .. }) | None => return false,
                }
            }
            rpc_out = recv_opt(rpc_out_rx.as_deref_mut()) => {
                match rpc_out {
                    Some(RpcOutbound { epoch, frame }) => {
                        if epoch != session_id {
                            continue;
                        }
                        let send_res = tokio::select! {
                            biased;
                            _ = &mut stop_fut => return true,
                            res = client.send_rpc_frame(frame) => res,
                        };
                        match send_res {
                            Ok(()) => shared.update_metrics_from(client),
                            Err(_) => {
                                return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                            }
                        }
                    }
                    // Park closed `rpc_out_rx` instead of exiting early so `flush_and_shutdown`
                    // still drains queued `outbound_rx` frames in FIFO order through `FlushAndClose`.
                    None => {
                        rpc_out_rx = None;
                    }
                }
            }
            cmd = outbound_rx.recv() => {
                match cmd {
                    Some(OutboundCmd::Events { session_id: cmd_sid, sequence, bytes }) => {
                        if cmd_sid != session_id {
                            shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        match client.send_events_with_sequence(sequence, bytes) {
                            Ok(()) => shared.update_metrics_from(client),
                            Err(NvWireTransportError::Backpressure(_)) => {
                                shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(_) => {
                                return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                            }
                        }
                    }
                    Some(OutboundCmd::Frame { session_id: cmd_sid, frame }) => {
                        if cmd_sid != session_id {
                            shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        match client.send_frame(&frame) {
                            Ok(()) => shared.update_metrics_from(client),
                            Err(NvWireTransportError::Backpressure(_)) => {
                                shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(_) => {
                                return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                            }
                        }
                    }
                    Some(OutboundCmd::Datagram { session_id: cmd_sid, frame }) => {
                        if cmd_sid != session_id {
                            shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        match client.send_datagram(&frame) {
                            Ok(()) => shared.update_metrics_from(client),
                            Err(NvWireTransportError::Backpressure(_)) => {
                                shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(_) => {
                                return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                            }
                        }
                    }
                    Some(OutboundCmd::RequestKeyframe { session_id: cmd_sid }) => {
                        if cmd_sid != session_id {
                            continue;
                        }
                        // Control recovery requests must never be silently dropped under outbound
                        // backpressure; await capacity under `stop_fut` so `WireResyncState` never wedges.
                        let send_res = tokio::select! {
                            biased;
                            _ = &mut stop_fut => return true,
                            res = client.send_keyframe_request_async(false) => res,
                        };
                        match send_res {
                            Ok(()) => shared.update_metrics_from(client),
                            Err(_) => {
                                return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                            }
                        }
                    }
                    Some(OutboundCmd::FlushAndClose) => {
                        shared.stop.store(true, Ordering::Release);
                        return true;
                    }
                    None => return true,
                }
            }
            _ = shared.frame_ack.notified() => {
                while let Some((acked_seq, status)) = shared.frame_ack.take_for_session(session_id) {
                    let send_res = tokio::select! {
                        biased;
                        _ = &mut stop_fut => return true,
                        res = client.send_frame_ack_async(acked_seq, status) => res,
                    };
                    match send_res {
                        Ok(()) => shared.update_metrics_from(client),
                        Err(_) => {
                            return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                        }
                    }
                }
            }
            ev = client.next_inbound_event() => {
                match ev {
                    Some(ClientInboundEvent::Frame(frame)) => {
                        let is_keyframe = frame.kind == NvWireKind::SceneKeyframe;
                        let item = WireInboundItem::Frame { session_id, frame };
                        if !push_inbound_item(inbound_tx, inbound_drain, item, session_id, shared) {
                            return true;
                        }
                        if is_keyframe {
                            shared.record_delivered_keyframe();
                        }
                        // Update metrics AFTER enqueueing so observing `frames_received >= N`
                        // guarantees those frames are already visible in `inbound_rx`.
                        shared.update_metrics_from(client);
                        shared.fire_wake();
                    }
                    Some(ClientInboundEvent::Overflowed) => {
                        if !push_inbound_overflow(inbound_tx, inbound_drain, session_id, shared) {
                            return true;
                        }
                        shared.update_metrics_from(client);
                        shared.fire_wake();
                    }
                    None => {
                        return drain_buffered_client_rpc(client, &mut client_rpc_rx, shared).await;
                    }
                }
            }
        }
    }
}

fn drain_stale_outbound(outbound_rx: &mut mpsc::Receiver<OutboundCmd>, shared: &SharedState) {
    while let Ok(cmd) = outbound_rx.try_recv() {
        if matches!(
            cmd,
            OutboundCmd::Events { .. } | OutboundCmd::Frame { .. } | OutboundCmd::Datagram { .. }
        ) {
            shared.dropped_outbound.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn drain_stale_rpc_outbound(rpc_out_rx: &mut mpsc::Receiver<RpcOutbound>, ended_session_id: u64) {
    while let Ok(cmd) = rpc_out_rx.try_recv() {
        debug_assert!(cmd.epoch <= ended_session_id);
        let _ = cmd;
    }
}
