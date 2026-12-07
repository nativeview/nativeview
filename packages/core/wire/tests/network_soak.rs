//! Real-network UDP & TCP fault-injection soak suite for `nativeview-wire`:
//! - Sustained QUIC frame + concurrent `RpcLane` burst under symmetric/asymmetric packet loss,
//!   deterministic burst drops, and bounded out-of-order jitter.
//! - Mid-flight live QUIC NAT source-port rebinding verifying `Connection::remote_address()`
//!   migration without disconnecting and with zero lost RPCs or frames.
//! - Hard UDP blackhole outage + link restoration driving `ReconnectingWireClient` exponential
//!   backoff, `RpcLane` epoch failover, and `KeyframeRequest` / `WireResyncState` recovery.
//! - Hard TCP/WSS blackhole outage + link restoration driving `ReconnectingWireClient` reconnect
//!   and `KeyframeRequest` / `RpcLane` recovery.

mod soak_relay;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use nativeview_wire::{
    generate_bearer_token, parse_wire_uri, NvWireChannel, NvWireClient, NvWireClientConfig,
    NvWireFrame, NvWireKind, NvWirePeerEvent, NvWireServer, NvWireServerConfig,
    NvWireServerEvent, NvWireTransportKind, ReconnectConfig, ReconnectingWireClient, RpcLaneEvent,
    WireInboundItem, WireResyncState,
};
use soak_relay::{TcpFaultRelay, UdpFaultConfig, UdpFaultRelay};
use tokio::task::AbortHandle;

fn encode_rpc_wire(seq: u32, req_id: u32, tag: &[u8]) -> Bytes {
    let mut payload = Vec::with_capacity(4 + tag.len());
    payload.extend_from_slice(&req_id.to_le_bytes());
    payload.extend_from_slice(tag);
    Bytes::from(
        NvWireFrame::new(NvWireKind::Rpc, seq, payload)
            .with_channel(NvWireChannel::Rpc)
            .encode()
            .expect("encode rpc frame"),
    )
}

fn decode_rpc_id(payload: &[u8]) -> u32 {
    let bytes: [u8; 4] = payload[..4].try_into().expect("4-byte rpc id");
    u32::from_le_bytes(bytes)
}

fn spawn_rpc_echo_server(
    mut peer_events: tokio::sync::mpsc::Receiver<NvWirePeerEvent>,
    rpc_handle: nativeview_wire::NvWireRpcHandle,
) -> AbortHandle {
    tokio::spawn(async move {
        while let Some(ev) = peer_events.recv().await {
            if let NvWirePeerEvent::Frame { session_id, frame } = ev {
                let req_id = decode_rpc_id(&frame.payload);
                let mut reply_payload = Vec::with_capacity(frame.payload.len() + 3);
                reply_payload.extend_from_slice(&req_id.to_le_bytes());
                reply_payload.extend_from_slice(b"ok:");
                reply_payload.extend_from_slice(&frame.payload[4..]);
                let wire = Bytes::from(
                    NvWireFrame::new(NvWireKind::Rpc, frame.sequence, reply_payload)
                        .with_channel(NvWireChannel::Rpc)
                        .encode()
                        .expect("encode rpc reply"),
                );
                let _ = rpc_handle.send_to_peer(session_id, wire).await;
            }
        }
    })
    .abort_handle()
}

fn spawn_keyframe_responder(
    server: Arc<NvWireServer>,
    mut server_events: tokio::sync::mpsc::Receiver<NvWireServerEvent>,
    prefix: &'static str,
    base_seq: u32,
) -> (Arc<AtomicU32>, Arc<AtomicU32>, AbortHandle) {
    let served = Arc::new(AtomicU32::new(0));
    let sync_barriers = Arc::new(AtomicU32::new(0));
    let ctr = Arc::clone(&served);
    let sync_ctr = Arc::clone(&sync_barriers);
    let handle = tokio::spawn(async move {
        while let Some(ev) = server_events.recv().await {
            if let NvWireServerEvent::Frame {
                session_id, frame, ..
            } = ev
            {
                match frame.kind {
                    NvWireKind::KeyframeRequest => {
                        let n = ctr.fetch_add(1, Ordering::AcqRel) + 1;
                        let _ = server.send_scene_keyframe_to_peer(
                            session_id,
                            base_seq + n,
                            format!("{prefix}{n}").as_bytes(),
                        );
                    }
                    NvWireKind::EventBatch if frame.payload == b"stream0-sync" => {
                        sync_ctr.fetch_add(1, Ordering::AcqRel);
                    }
                    _ => {}
                }
            }
        }
    })
    .abort_handle();
    (served, sync_barriers, handle)
}

/// Awaits an RPC lane event matching `pred`, returning `None` on timeout.
async fn wait_rpc_event<T>(
    events: &mut tokio::sync::mpsc::Receiver<RpcLaneEvent>,
    timeout: Duration,
    mut pred: impl FnMut(RpcLaneEvent) -> Option<T>,
) -> Option<T> {
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(100), events.recv()).await
            && let Some(val) = pred(ev)
        {
            return Some(val);
        }
    }
    None
}

async fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let dl = Instant::now() + timeout;
    while !cond() && Instant::now() < dl {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    cond()
}

/// Drains `ReconnectingWireClient` items through `WireResyncState` until `stop(frame)` returns
/// `true`. Returns `(entered_reconnect_wait, matched)`.
async fn drain_resync(
    client: &mut ReconnectingWireClient,
    resync: &mut WireResyncState,
    has_prior_state: &mut bool,
    timeout: Duration,
    mut stop: impl FnMut(&NvWireFrame) -> bool,
) -> (bool, bool) {
    let mut entered_wait = false;
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if let Some(item) = client.try_recv_item() {
            match item {
                WireInboundItem::SessionStarted { session_id, reconnected } => {
                    resync.on_session_started(session_id, reconnected, *has_prior_state);
                    if reconnected {
                        entered_wait |= resync.is_waiting_for_keyframe();
                    }
                }
                WireInboundItem::Frame { frame, .. } => {
                    let is_kf = frame.kind == NvWireKind::SceneKeyframe;
                    if resync.should_apply(is_kf, frame.sequence == 1) {
                        *has_prior_state = true;
                        if is_kf {
                            resync.mark_keyframe_applied();
                        }
                        if stop(&frame) {
                            return (entered_wait, true);
                        }
                    }
                }
                WireInboundItem::Overflowed { .. } => {}
            }
        } else {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    (entered_wait, false)
}

#[tokio::test]
async fn quic_soak_loss_bursts_reordering_preserves_all_rpcs_and_converges_scene() {
    let token = generate_bearer_token();
    let server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"), "127.0.0.1:0".parse().expect("wss"), token.clone(),
    ))
    .await
    .expect("bind server");
    let peer_events = server.take_peer_events().expect("take_peer_events");
    let echo_task = spawn_rpc_echo_server(peer_events, server.rpc_handle());

    let relay = UdpFaultRelay::start(
        server.quic_addr(),
        UdpFaultConfig {
            seed: 0x50A4_0001,
            c2s_drop_bps: 1000, // 10% client->server random loss
            s2c_drop_bps: 1200, // 12% asymmetric server->client random loss
            burst_every_n: 27,  // deterministic 4-packet consecutive burst drops
            burst_len: 4,
            min_jitter_ms: 2,
            max_jitter_ms: 14,
        },
    )
    .await;

    let mut client_cfg = NvWireClientConfig::new(token, "soak-loss-client")
        .with_cert_sha256(server.cert_sha256());
    client_cfg.connect_timeout = Duration::from_secs(10);
    let client = NvWireClient::connect_quic(relay.listen_addr(), &client_cfg)
        .await
        .expect("QUIC connect through 10% lossy/reordering relay");
    assert_eq!(client.transport_kind(), NvWireTransportKind::Quic);
    assert!(client.has_dedicated_rpc_stream());
    let mut rpc_lane = client.take_rpc_lane().expect("take_rpc_lane");

    const TOTAL_FRAMES: u32 = 100;
    const TOTAL_RPCS: u32 = 80;

    let rpc_sender = rpc_lane.sender.clone();
    let rpc_send_task = tokio::spawn(async move {
        for id in 1..=TOTAL_RPCS {
            let tag = format!("call-{id:03}");
            rpc_sender
                .send(rpc_lane.initial_epoch, encode_rpc_wire(id, id, tag.as_bytes()))
                .await
                .expect("send rpc request");
            if id % 10 == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    });

    server
        .broadcast_scene_keyframe(1, b"scene-kf-initial-payload")
        .expect("broadcast initial keyframe");
    for seq in 2..=TOTAL_FRAMES {
        server
            .broadcast_command_delta(seq, format!("scene-delta-{seq:03}").as_bytes())
            .expect("broadcast command delta");
        if seq % 4 == 0 {
            let dgram = NvWireFrame::new(
                NvWireKind::Presence,
                seq,
                format!("cursor:{seq}").into_bytes(),
            )
            .with_channel(NvWireChannel::Presence);
            server.broadcast_datagram(&dgram).expect("broadcast datagram");
        }
        if seq % 10 == 0 {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
    }

    rpc_send_task.await.expect("rpc sender finished");

    let mut received_rpcs: HashMap<u32, Vec<u8>> = HashMap::with_capacity(TOTAL_RPCS as usize);
    let mut last_scene_seq = 0u32;
    let mut scene_frames = 0u32;
    let mut presence_datagrams = 0u32;
    let deadline = Instant::now() + Duration::from_secs(15);

    while (received_rpcs.len() < TOTAL_RPCS as usize || last_scene_seq < TOTAL_FRAMES)
        && Instant::now() < deadline
    {
        tokio::select! {
            ev = tokio::time::timeout(Duration::from_millis(250), rpc_lane.events.recv()) => {
                if let Ok(Some(RpcLaneEvent::Frame(f))) = ev {
                    let id = decode_rpc_id(&f.payload);
                    let expected = format!("ok:call-{id:03}");
                    assert_eq!(&f.payload[4..], expected.as_bytes(), "corrupted RPC reply {id}");
                    assert!(received_rpcs.insert(id, f.payload).is_none(), "duplicate RPC {id}");
                }
            }
            frame = client.recv_frame_async(Duration::from_millis(250)) => {
                if let Some(f) = frame {
                    match f.kind {
                        NvWireKind::SceneKeyframe | NvWireKind::CommandDelta => {
                            assert!(f.sequence > last_scene_seq, "scene stream went backwards");
                            last_scene_seq = f.sequence;
                            scene_frames += 1;
                        }
                        NvWireKind::Presence => {
                            assert!(f.payload.starts_with(b"cursor:"), "corrupted Presence datagram");
                            presence_datagrams += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    assert_eq!(received_rpcs.len(), TOTAL_RPCS as usize, "must lose ZERO RPCs under loss/bursts");
    assert_eq!(last_scene_seq, TOTAL_FRAMES, "must converge to latest scene frame");
    assert_eq!(scene_frames, TOTAL_FRAMES, "reliable scene stream must deliver every frame");
    assert!(
        presence_datagrams > 0,
        "must deliver unreliable RFC 9221 Presence datagrams alongside reliable frames"
    );
    assert!(client.is_connected());

    let stats = relay.stats();
    assert!(
        stats.c2s_forwarded > 0 && stats.s2c_forwarded > 0,
        "relay must forward in both dirs: {stats:?}"
    );
    assert!(stats.c2s_dropped > 0 && stats.s2c_dropped > 0, "relay must drop in both dirs: {stats:?}");
    assert!(stats.burst_drops > 0, "relay must execute deterministic burst drops: {stats:?}");
    assert!(stats.reordered_packets > 0, "relay must reorder datagrams: {stats:?}");

    echo_task.abort();
    client.close_graceful(Duration::from_millis(100)).await;
    server.shutdown();
}

#[tokio::test]
async fn quic_live_nat_rebinding_migrates_connection_mid_flight_with_zero_drops() {
    let token = generate_bearer_token();
    let server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"), "127.0.0.1:0".parse().expect("wss"), token.clone(),
    ))
    .await
    .expect("bind server");
    let mut server_events = server.take_server_events().expect("take_server_events");
    let peer_events = server.take_peer_events().expect("take_peer_events");
    let echo_task = spawn_rpc_echo_server(peer_events, server.rpc_handle());

    let relay = UdpFaultRelay::start(
        server.quic_addr(),
        UdpFaultConfig {
            seed: 0x50A4_0002,
            c2s_drop_bps: 500, // 5% loss while migrating
            s2c_drop_bps: 500,
            burst_every_n: 0,
            burst_len: 0,
            min_jitter_ms: 2,
            max_jitter_ms: 8,
        },
    )
    .await;
    let addr0 = relay.upstream_addr();

    let mut client_cfg = NvWireClientConfig::new(token, "nat-rebind-client")
        .with_cert_sha256(server.cert_sha256());
    client_cfg.connect_timeout = Duration::from_secs(10);
    let client = NvWireClient::connect_quic(relay.listen_addr(), &client_cfg)
        .await
        .expect("QUIC connect through NAT relay");
    let mut rpc_lane = client.take_rpc_lane().expect("take_rpc_lane");

    let sid = match tokio::time::timeout(Duration::from_secs(3), server_events.recv())
        .await
        .expect("PeerConnected timeout")
        .expect("PeerConnected")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => unreachable!("expected PeerConnected, got {other:?}"),
    };
    assert_eq!(server.peer_remote_addr(sid), Some(addr0));

    let mut expected_rpcs = HashSet::new();
    let mut next_frame_seq = 1u32;
    let mut next_rpc_id = 1u32;
    let mut observed_addrs = vec![addr0];

    for phase in 0..3u32 {
        if phase > 0 {
            let new_addr = relay.trigger_nat_rebind().await;
            assert_ne!(new_addr, *observed_addrs.last().expect("prev addr"));
            observed_addrs.push(new_addr);
        }

        for _ in 0..15 {
            let rpc_id = next_rpc_id;
            next_rpc_id += 1;
            expected_rpcs.insert(rpc_id);
            let tag = format!("nat-p{phase}-{rpc_id:02}");
            rpc_lane
                .sender
                .send(rpc_lane.initial_epoch, encode_rpc_wire(rpc_id, rpc_id, tag.as_bytes()))
                .await
                .expect("send rpc across NAT rebind");

            let seq = next_frame_seq;
            next_frame_seq += 1;
            server
                .broadcast_command_delta(seq, format!("frame-{seq}").as_bytes())
                .expect("broadcast delta across NAT rebind");
        }

        let want_addr = *observed_addrs.last().expect("target addr");
        assert!(
            wait_until(Duration::from_secs(5), || server.peer_remote_addr(sid) == Some(want_addr)).await,
            "phase {phase}: QUIC server must observe client-address migration to {want_addr}"
        );
    }

    let total_rpcs = (next_rpc_id - 1) as usize;
    let total_frames = next_frame_seq - 1;
    let mut got_rpcs = HashSet::new();
    let mut last_frame = 0u32;
    let deadline = Instant::now() + Duration::from_secs(10);

    while (got_rpcs.len() < total_rpcs || last_frame < total_frames) && Instant::now() < deadline {
        tokio::select! {
            ev = tokio::time::timeout(Duration::from_millis(200), rpc_lane.events.recv()) => {
                if let Ok(Some(RpcLaneEvent::Frame(f))) = ev {
                    let id = decode_rpc_id(&f.payload);
                    assert!(f.payload[4..].starts_with(b"ok:nat-"));
                    got_rpcs.insert(id);
                }
            }
            frame = client.recv_frame_async(Duration::from_millis(200)) => {
                if let Some(f) = frame && f.kind == NvWireKind::CommandDelta {
                    assert_eq!(f.sequence, last_frame + 1, "ordered scene delivery across NAT rebind");
                    last_frame = f.sequence;
                }
            }
        }
    }

    assert_eq!(got_rpcs, expected_rpcs, "zero RPCs may be lost across 2 live NAT rebinds");
    assert_eq!(last_frame, total_frames, "zero frames may be lost across 2 live NAT rebinds");
    assert!(client.is_connected(), "QUIC session must stay connected across NAT migration");
    assert_eq!(relay.stats().nat_rebinds, 2);
    assert!(server_events.try_recv().is_err(), "no PeerDisconnected may fire on NAT migration");

    echo_task.abort();
    client.close_graceful(Duration::from_millis(100)).await;
    server.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quic_reconnecting_client_survives_hard_blackhole_with_backoff_keyframe_resync_and_rpc_recovery() {
    let token = generate_bearer_token();
    let server = Arc::new(
        NvWireServer::bind_async(
            NvWireServerConfig::new(
                "127.0.0.1:0".parse().expect("quic bind"),
                "127.0.0.1:0".parse().expect("wss bind"),
                token.clone(),
            )
            .with_quic_keep_alive(Some(Duration::from_millis(100)))
            .with_quic_idle_timeout(Some(Duration::from_millis(600))),
        )
        .await
        .expect("bind server"),
    );
    let server_events = server.take_server_events().expect("take_server_events");
    let peer_events = server.take_peer_events().expect("take_peer_events");
    let echo_task = spawn_rpc_echo_server(peer_events, server.rpc_handle());
    let (kf_served, sync_barriers, kf_task) =
        spawn_keyframe_responder(Arc::clone(&server), server_events, "resync-keyframe-", 100);

    let relay = UdpFaultRelay::start(
        server.quic_addr(),
        UdpFaultConfig {
            seed: 0x50A4_0003, c2s_drop_bps: 0, s2c_drop_bps: 0,
            burst_every_n: 0, burst_len: 0, min_jitter_ms: 0, max_jitter_ms: 0,
        },
    )
    .await;

    let uri = parse_wire_uri(&format!("quic://{}", relay.listen_addr())).expect("quic uri");
    let mut client_cfg = NvWireClientConfig::new(token, "blackhole-quic-client")
        .with_cert_sha256(server.cert_sha256())
        .with_quic_keep_alive(Some(Duration::from_millis(100)))
        .with_quic_idle_timeout(Some(Duration::from_millis(600)));
    client_cfg.connect_timeout = Duration::from_millis(350);

    let mut client = ReconnectingWireClient::connect_sync(
        uri, client_cfg,
        ReconnectConfig { initial_backoff: Duration::from_millis(40), max_backoff: Duration::from_millis(200) },
        None,
    )
    .expect("initial QUIC connect_sync");
    let mut rpc_lane = client.take_rpc_lane().expect("take_rpc_lane");
    let epoch1 = rpc_lane.initial_epoch;
    assert_eq!(epoch1, 1);

    let mut resync = WireResyncState::new();
    let mut has_prior_state = false;
    server.broadcast_scene_keyframe(1, b"kf-epoch-1").expect("kf 1");
    server.broadcast_command_delta(2, b"delta-epoch-1").expect("delta 1");
    let (_, got_epoch1_delta) = drain_resync(
        &mut client, &mut resync, &mut has_prior_state, Duration::from_secs(3),
        |f| f.sequence == 2,
    )
    .await;
    assert!(got_epoch1_delta);

    rpc_lane
        .sender
        .send(epoch1, encode_rpc_wire(1, 1, b"ep1"))
        .await
        .expect("send epoch 1 rpc");
    wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Frame(f) => {
            assert_eq!(decode_rpc_id(&f.payload), 1);
            assert_eq!(&f.payload[4..], b"ok:ep1");
            Some(())
        }
        _ => None,
    })
    .await
    .expect("epoch 1 RPC reply");

    // Hard UDP blackhole -> QUIC idle timeout -> exponential backoff retries.
    relay.set_blackhole(true);
    assert!(
        wait_until(Duration::from_secs(4), || !client.is_connected()).await,
        "QUIC client must detect hard UDP blackhole"
    );

    let disc_ep = wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Disconnected { epoch } => Some(epoch),
        _ => None,
    })
    .await
    .expect("RpcLane Disconnected on blackhole");
    assert_eq!(disc_ep, epoch1);

    // Hold outage until reconnect loop records a real failure across backoff, then restore link.
    assert!(
        wait_until(Duration::from_secs(3), || {
            !client.is_connected() && client.last_error().is_some()
        })
        .await,
        "QUIC reconnect loop must record a connect failure while blackholed"
    );
    relay.set_blackhole(false);

    assert!(
        wait_until(Duration::from_secs(6), || client.is_connected() && client.reconnect_count() >= 1).await
    );

    let epoch2 = wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Connected { epoch } if epoch > epoch1 => Some(epoch),
        _ => None,
    })
    .await
    .expect("RpcLane epoch 2 Connected");

    // Stale epoch-1 RPC must be dropped; epoch-2 RPC succeeds cleanly.
    rpc_lane
        .sender
        .send(epoch1, encode_rpc_wire(99, 99, b"stale"))
        .await
        .expect("queue stale epoch1 rpc");
    rpc_lane
        .sender
        .send(epoch2, encode_rpc_wire(2, 2, b"ep2"))
        .await
        .expect("queue epoch2 rpc");

    wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Frame(f) => {
            let id = decode_rpc_id(&f.payload);
            assert_ne!(id, 99, "stale epoch-1 RPC must NEVER leak onto epoch 2");
            assert_eq!(id, 2);
            assert_eq!(&f.payload[4..], b"ok:ep2");
            Some(())
        }
        _ => None,
    })
    .await
    .expect("epoch 2 RPC reply");

    let (entered_wait, saw_resync_kf) = drain_resync(
        &mut client, &mut resync, &mut has_prior_state, Duration::from_secs(4),
        |f| {
            if f.kind == NvWireKind::SceneKeyframe {
                assert!(f.payload.starts_with(b"resync-keyframe-"));
                true
            } else {
                false
            }
        },
    )
    .await;
    assert!(entered_wait, "WireResyncState must gate deltas on reconnect until keyframe");
    assert!(saw_resync_kf, "client must receive server resync SceneKeyframe after blackhole");
    assert!(!resync.is_waiting_for_keyframe());
    // Push a stream-0 FIFO barrier so the server has strictly processed `KEYFRAME_REQ_RECONNECT_INIT`
    // before we assert deduplication (`kf_served == 1`).
    client
        .send_events(b"stream0-sync".to_vec())
        .expect("send stream-0 FIFO barrier");
    assert!(
        wait_until(Duration::from_secs(3), || sync_barriers.load(Ordering::Acquire) >= 1).await,
        "server must process stream-0 barrier behind KEYFRAME_REQ_RECONNECT_INIT"
    );
    assert_eq!(
        kf_served.load(Ordering::Acquire),
        1,
        "join + reconnect-init KeyframeRequest must deduplicate to exactly ONE resync keyframe"
    );

    server.broadcast_command_delta(200, b"post-resync-delta").expect("delta 200");
    let post = client.recv_frame_timeout(Duration::from_secs(3)).expect("post-resync delta");
    assert_eq!(post.sequence, 200);
    assert_eq!(post.payload, b"post-resync-delta");

    client.shutdown();
    kf_task.abort();
    echo_task.abort();
    server.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wss_reconnecting_client_survives_tcp_blackhole_with_keyframe_resync_and_rpc_recovery() {
    let token = generate_bearer_token();
    let server = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic bind"),
            "127.0.0.1:0".parse().expect("wss bind"),
            token.clone(),
        ))
        .await
        .expect("bind server"),
    );
    let server_events = server.take_server_events().expect("take_server_events");
    let peer_events = server.take_peer_events().expect("take_peer_events");
    let echo_task = spawn_rpc_echo_server(peer_events, server.rpc_handle());
    let (kf_served, sync_barriers, kf_task) =
        spawn_keyframe_responder(Arc::clone(&server), server_events, "wss-resync-kf-", 500);

    let tcp_relay = TcpFaultRelay::start(server.wss_addr()).await;
    let uri = parse_wire_uri(&format!("wss://{}/nativeview-wire", tcp_relay.listen_addr()))
        .expect("wss uri");
    let client_cfg = NvWireClientConfig::new(token, "blackhole-wss-client")
        .with_cert_sha256(server.cert_sha256());

    let mut client = ReconnectingWireClient::connect_sync(
        uri, client_cfg,
        ReconnectConfig { initial_backoff: Duration::from_millis(30), max_backoff: Duration::from_millis(150) },
        None,
    )
    .expect("initial WSS connect_sync");
    assert_eq!(client.transport_kind(), NvWireTransportKind::Wss);
    let mut rpc_lane = client.take_rpc_lane().expect("take_rpc_lane");
    let epoch1 = rpc_lane.initial_epoch;

    let mut resync = WireResyncState::new();
    let mut has_prior_state = false;
    server.broadcast_scene_keyframe(1, b"wss-kf-1").expect("wss kf 1");
    server.broadcast_command_delta(2, b"wss-delta-1").expect("wss delta 1");
    let (_, got_ep1) = drain_resync(
        &mut client, &mut resync, &mut has_prior_state, Duration::from_secs(3),
        |f| f.sequence == 2,
    )
    .await;
    assert!(got_ep1, "must receive initial WSS keyframe + delta");

    tcp_relay.set_blackhole(true);
    assert!(
        wait_until(Duration::from_secs(3), || {
            !client.is_connected() && client.last_error().is_some()
        })
        .await,
        "WSS reconnect loop must detect severed TCP link and record error"
    );
    let disc_ep = wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Disconnected { epoch } => Some(epoch),
        _ => None,
    })
    .await
    .expect("WSS RpcLane Disconnected on TCP cut");
    assert_eq!(disc_ep, epoch1);

    tcp_relay.set_blackhole(false);
    assert!(
        wait_until(Duration::from_secs(5), || client.is_connected() && client.reconnect_count() >= 1).await
    );

    let (entered_wait, saw_resync_kf) = drain_resync(
        &mut client, &mut resync, &mut has_prior_state, Duration::from_secs(4),
        |f| {
            if f.kind == NvWireKind::SceneKeyframe {
                assert!(f.payload.starts_with(b"wss-resync-kf-"));
                true
            } else {
                false
            }
        },
    )
    .await;
    assert!(entered_wait, "WireResyncState must gate deltas on WSS reconnect until keyframe");
    assert!(saw_resync_kf, "client must receive WSS resync SceneKeyframe after TCP cut");
    assert!(!resync.is_waiting_for_keyframe());

    // Stream-0 FIFO barrier proving `KEYFRAME_REQ_RECONNECT_INIT` was processed and deduplicated.
    client
        .send_events(b"stream0-sync".to_vec())
        .expect("send WSS stream-0 FIFO barrier");
    assert!(
        wait_until(Duration::from_secs(3), || sync_barriers.load(Ordering::Acquire) >= 1).await,
        "server must process WSS stream-0 barrier behind KEYFRAME_REQ_RECONNECT_INIT"
    );
    assert_eq!(
        kf_served.load(Ordering::Acquire),
        1,
        "WSS join + reconnect-init KeyframeRequest must deduplicate to exactly ONE resync keyframe"
    );

    let epoch2 = wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Connected { epoch } if epoch > epoch1 => Some(epoch),
        _ => None,
    })
    .await
    .expect("WSS RpcLane epoch 2 Connected");

    // Stale epoch-1 RPC must be dropped; epoch-2 RPC succeeds cleanly.
    rpc_lane
        .sender
        .send(epoch1, encode_rpc_wire(99, 99, b"wss-stale"))
        .await
        .expect("queue stale wss epoch1 rpc");
    rpc_lane
        .sender
        .send(epoch2, encode_rpc_wire(7, 7, b"wss-ep2"))
        .await
        .expect("send wss epoch2 rpc");
    wait_rpc_event(&mut rpc_lane.events, Duration::from_secs(3), |ev| match ev {
        RpcLaneEvent::Frame(f) => {
            let id = decode_rpc_id(&f.payload);
            assert_ne!(id, 99, "stale epoch-1 RPC must NEVER leak onto WSS epoch 2");
            assert_eq!(id, 7);
            assert_eq!(&f.payload[4..], b"ok:wss-ep2");
            Some(())
        }
        _ => None,
    })
    .await
    .expect("WSS epoch 2 RPC reply");

    client.shutdown();
    kf_task.abort();
    echo_task.abort();
    server.shutdown();
}
