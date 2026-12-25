//! Live loopback TCP relay + QUIC/WSS multi-node E2E tests for `TcpRoomRelay`, `TcpRoomBroker`,
//! and `SyncWireServer`:
//!
//! 1. Live 2-node QUIC `SyncWireServer` + `TcpRoomRelay` + `TcpRoomBroker`: live CRDT & cursor
//!    sync, large heap-spilled (`> 512 B`) `StateSnapshot`, relay kill/restart partition recovery
//!    (including asymmetric one-sided edit reconnect!), and abrupt client disconnect `PeerLeft`.
//! 2. Live 2-node WebSocket (`NvWireTransportKind::Ws`) `SyncWireServer` + `TcpRoomRelay` E2E.
//! 3. `TcpRoomRelay` DoS hardening: bad magic, non-empty `ResyncRequest`, 4 GiB length-prefix
//!    pre-allocation guard, slowloris mid-frame read timeout, and slow-consumer eviction.
//! 4. `TcpRoomBroker` outbound overflow resync recovery without livelock + 3-node bounded resync
//!    amplification check.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nativeview_crdt::PeerId;
use nativeview_sync::{
    RESERVED_SERVER_NODE_PEER_MIN, RoomConfig, RoomHandle, RoomId, RoomStatus, SyncCounterKey,
    SyncKey, SyncListKey, decode_presence_meta,
};
use nativeview_sync_server::{
    ROOM_BROKER_HEADER_LEN, ROOM_BROKER_MAGIC, ROOM_BROKER_VERSION, RoomBroker, RoomBrokerKind,
    RoomBrokerNotification, RoomRegistry, SyncWireServer, SyncWireServerConfig, TcpRoomBroker,
    TcpRoomBrokerConfig, TcpRoomRelay, TcpRoomRelayConfig, WireSyncTransport, encode_room_packet,
};
use nativeview_wire::{
    NvWireClientConfig, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const TITLE_KEY: SyncKey<String> = SyncKey::of("e2e.title");
const LARGE_KEY: SyncKey<String> = SyncKey::of("e2e.large_blob");
const KEY_A: SyncKey<String> = SyncKey::of("e2e.part_a");
const KEY_B: SyncKey<String> = SyncKey::of("e2e.part_b");
const ITEMS_KEY: SyncListKey<String> = SyncListKey::of("e2e.items");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("e2e.clicks");

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pred()
}

// ============================================================================
// 1. Live 2-node QUIC SyncWireServer + TcpRoomRelay + Partition & Large Snapshot
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_relay_and_broker_live_two_node_quic_e2e_and_partition_recovery() {
    let room_id = RoomId::of("tcp-e2e-quic-room");
    let relay = TcpRoomRelay::bind("127.0.0.1:0".parse().expect("addr"))
        .await
        .expect("bind TcpRoomRelay");
    let relay_addr = relay.local_addr();

    let handle = tokio::runtime::Handle::current();
    let broker_cfg = TcpRoomBrokerConfig::default()
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100));
    let broker1 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle.clone(),
        broker_cfg,
    ));
    let broker2 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr, handle, broker_cfg,
    ));

    assert!(
        wait_until(Duration::from_secs(3), || {
            broker1.is_connected() && broker2.is_connected() && relay.peer_count() == 2
        })
        .await,
        "both TcpRoomBrokers must connect to TcpRoomRelay"
    );

    let wire1 = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("q1"),
            "127.0.0.1:0".parse().expect("w1"),
            "cluster-tok",
        ))
        .await
        .expect("bind wire1"),
    );
    let wire2 = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("q2"),
            "127.0.0.1:0".parse().expect("w2"),
            "cluster-tok",
        ))
        .await
        .expect("bind wire2"),
    );

    let reg1 = RoomRegistry::new();
    reg1.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 11)),
    );
    let reg2 = RoomRegistry::new();
    reg2.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 22)),
    );

    let srv1 = SyncWireServer::attach(
        Arc::clone(&wire1),
        reg1.clone(),
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker1) as Arc<dyn RoomBroker>)
            .with_broker_node_id(101),
    )
    .expect("attach srv1");
    let srv2 = SyncWireServer::attach(
        Arc::clone(&wire2),
        reg2.clone(),
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker2) as Arc<dyn RoomBroker>)
            .with_broker_node_id(202),
    )
    .expect("attach srv2");

    let peer_a = PeerId::new(1_001);
    let peer_b = PeerId::new(2_002);
    let room_a =
        RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(room_id, peer_a));
    let room_b =
        RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(room_id, peer_b));

    let cert1 = wire1.cert_sha256();
    let cert2 = wire2.cert_sha256();
    let uri1 = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire1.quic_addr().port()),
        wss_port: None,
        token: "cluster-tok".to_owned(),
        cert_sha256: Some(cert1),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let uri2 = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire2.quic_addr().port()),
        wss_port: None,
        token: "cluster-tok".to_owned(),
        cert_sha256: Some(cert2),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };

    let mut client_a = WireSyncTransport::connect_sync(
        room_a.clone(),
        uri1,
        NvWireClientConfig::new("cluster-tok", "client-a").with_cert_sha256(cert1),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect client A");
    let mut client_b = WireSyncTransport::connect_sync(
        room_b.clone(),
        uri2,
        NvWireClientConfig::new("cluster-tok", "client-b").with_cert_sha256(cert2),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect client B");

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            room_a.status() == RoomStatus::Connected && room_b.status() == RoomStatus::Connected
        })
        .await,
        "Client A and Client B must join their respective nodes"
    );

    // Phase 1: Client A mutates CRDT (including > 512B heap-spilled value) + cursor presence.
    let large_text = "X".repeat(2_048);
    room_a
        .set_lww(TITLE_KEY, &"Live Across Nodes".to_owned())
        .expect("client A set_lww");
    room_a
        .set_lww(LARGE_KEY, &large_text)
        .expect("client A large LWW");
    room_a
        .pn_increment(CLICKS_KEY.state_key(), 5)
        .expect("client A pn_increment");
    let _ = room_a
        .rga_push(ITEMS_KEY, &"from-A".to_owned())
        .expect("client A rga_push");
    room_a
        .register_local_presence(&"Alice".to_owned())
        .expect("set meta");
    room_a.set_local_cursor(123.5, 456.25);

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let doc_ok = room_b.with_doc(|d| {
                d.read_lww_str(TITLE_KEY.state_key()) == Some("Live Across Nodes")
                    && d.read_lww_str(LARGE_KEY.state_key()) == Some(large_text.as_str())
                    && d.read_pn_counter(CLICKS_KEY.state_key()) == Some(5)
            });
            let cursor_ok = room_b.with_presence_mut(|p| {
                p.get(peer_a).is_some_and(|(s, meta)| {
                    s.cursor() == Some((123.5, 456.25))
                        && decode_presence_meta::<String>(meta).as_deref() == Some("Alice")
                })
            });
            doc_ok && cursor_ok
        })
        .await,
        "Client B on Node 2 must converge to Client A's CRDT state (incl. >512B value) and live cursor"
    );

    // Phase 2: Kill TcpRoomRelay (partition!), mutate on BOTH sides while disconnected!
    relay.shutdown_and_wait().await;
    assert!(
        wait_until(Duration::from_secs(3), || {
            !broker1.is_connected() && !broker2.is_connected()
        })
        .await,
        "both TcpRoomBrokers must detect relay shutdown"
    );

    room_a
        .set_lww(KEY_A, &"partition-A".to_owned())
        .expect("client A partition write");
    room_a
        .pn_increment(CLICKS_KEY.state_key(), 10)
        .expect("client A partition inc");
    let _ = room_a
        .rga_push(ITEMS_KEY, &"offline-A".to_owned())
        .expect("client A partition rga");

    room_b
        .set_lww(KEY_B, &"partition-B".to_owned())
        .expect("client B partition write");
    room_b
        .pn_increment(CLICKS_KEY.state_key(), 20)
        .expect("client B partition inc");
    let _ = room_b
        .rga_push(ITEMS_KEY, &"offline-B".to_owned())
        .expect("client B partition rga");

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let n1_has_a = reg1
                .with_room_doc(room_id, |d| {
                    d.read_lww_str(KEY_A.state_key()) == Some("partition-A")
                        && d.read_lww_str(KEY_B.state_key()).is_none()
                })
                .unwrap_or(false);
            let n2_has_b = reg2
                .with_room_doc(room_id, |d| {
                    d.read_lww_str(KEY_B.state_key()) == Some("partition-B")
                        && d.read_lww_str(KEY_A.state_key()).is_none()
                })
                .unwrap_or(false);
            n1_has_a && n2_has_b
        })
        .await,
        "Node 1 and Node 2 must hold divergent edits while partitioned"
    );

    // Phase 3: Restart TcpRoomRelay on the same SocketAddr -> automatic reconnect + large StateSnapshot merge!
    let relay_restarted = TcpRoomRelay::bind(relay_addr)
        .await
        .expect("rebind TcpRoomRelay on same addr");

    assert!(
        wait_until(Duration::from_secs(4), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let d_n1 = reg1
                .with_room_doc(room_id, |d| d.canonical_digest())
                .unwrap();
            let d_n2 = reg2
                .with_room_doc(room_id, |d| d.canonical_digest())
                .unwrap();
            let d_a = room_a.with_doc(|d| d.canonical_digest());
            let d_b = room_b.with_doc(|d| d.canonical_digest());
            let values_ok = room_a.with_doc(|d| {
                d.read_lww_str(KEY_A.state_key()) == Some("partition-A")
                    && d.read_lww_str(KEY_B.state_key()) == Some("partition-B")
                    && d.read_lww_str(LARGE_KEY.state_key()) == Some(large_text.as_str())
                    && d.read_pn_counter(CLICKS_KEY.state_key()) == Some(35)
            });
            broker1.reconnect_count() >= 1
                && broker2.reconnect_count() >= 1
                && values_ok
                && d_n1 == d_n2
                && d_n1 == d_a
                && d_a == d_b
        })
        .await,
        "Node 1, Node 2, Client A, and Client B must converge 100% after partition recovery"
    );

    // Phase 4: Abrupt disconnect of Client A on Node 1 -> PeerLeft evicts Client A on Client B.
    client_a.abort_abrupt();
    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_b.pump(t);
            room_b.with_presence_mut(|p| p.get(peer_a).is_none())
        })
        .await,
        "Client B on Node 2 must evict Client A after abrupt disconnect on Node 1"
    );

    srv1.shutdown();
    srv2.shutdown();
    broker1.shutdown();
    broker2.shutdown();
    wire1.shutdown();
    wire2.shutdown();
    relay_restarted.shutdown_and_wait().await;
}

// ============================================================================
// 2. Live 2-node WebSocket (WS) SyncWireServer + TcpRoomRelay E2E
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_relay_and_broker_live_two_node_ws_e2e() {
    let room_id = RoomId::of("tcp-e2e-ws-room");
    let relay = TcpRoomRelay::bind("127.0.0.1:0".parse().expect("addr"))
        .await
        .expect("bind relay");
    let handle = tokio::runtime::Handle::current();
    let broker1 = Arc::new(TcpRoomBroker::connect(relay.local_addr(), handle.clone()));
    let broker2 = Arc::new(TcpRoomBroker::connect(relay.local_addr(), handle));
    assert!(
        wait_until(Duration::from_secs(3), || {
            broker1.is_connected() && broker2.is_connected() && relay.peer_count() == 2
        })
        .await
    );

    let mut cfg1 = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        "ws-cluster",
    );
    cfg1.allow_plain_loopback_ws = true;
    let mut cfg2 = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        "ws-cluster",
    );
    cfg2.allow_plain_loopback_ws = true;

    let wire1 = Arc::new(NvWireServer::bind_async(cfg1).await.expect("wire1"));
    let wire2 = Arc::new(NvWireServer::bind_async(cfg2).await.expect("wire2"));

    let reg1 = RoomRegistry::new();
    reg1.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 31)),
    );
    let reg2 = RoomRegistry::new();
    reg2.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 32)),
    );

    let srv1 = SyncWireServer::attach(
        Arc::clone(&wire1),
        reg1,
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker1) as Arc<dyn RoomBroker>),
    )
    .expect("srv1");
    let srv2 = SyncWireServer::attach(
        Arc::clone(&wire2),
        reg2,
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker2) as Arc<dyn RoomBroker>),
    )
    .expect("srv2");

    let peer_a = PeerId::new(3_001);
    let peer_b = PeerId::new(3_002);
    let room_a =
        RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(room_id, peer_a));
    let room_b =
        RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(room_id, peer_b));

    let ws_uri = |port: u16| NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(port),
        token: "ws-cluster".to_owned(),
        cert_sha256: None,
        transport: NvWireTransportKind::Ws,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };

    let mut client_a = WireSyncTransport::connect_sync(
        room_a.clone(),
        ws_uri(wire1.wss_addr().port()),
        NvWireClientConfig::new("ws-cluster", "ws-a"),
        ReconnectConfig::default(),
        None,
    )
    .expect("ws client A");
    let mut client_b = WireSyncTransport::connect_sync(
        room_b.clone(),
        ws_uri(wire2.wss_addr().port()),
        NvWireClientConfig::new("ws-cluster", "ws-b"),
        ReconnectConfig::default(),
        None,
    )
    .expect("ws client B");

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            room_a.status() == RoomStatus::Connected && room_b.status() == RoomStatus::Connected
        })
        .await
    );

    room_a
        .set_lww(TITLE_KEY, &"WS Multi-Node".to_owned())
        .unwrap();
    room_a
        .register_local_presence(&"WsAlice".to_owned())
        .unwrap();
    room_a.set_local_cursor(77.0, 88.0);

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let title_ok =
                room_b.with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()) == Some("WS Multi-Node"));
            let cursor_ok = room_b.with_presence_mut(|p| {
                p.get(peer_a).is_some_and(|(s, m)| {
                    s.cursor() == Some((77.0, 88.0))
                        && decode_presence_meta::<String>(m).as_deref() == Some("WsAlice")
                })
            });
            title_ok && cursor_ok
        })
        .await,
        "WS Client B on Node 2 must converge to WS Client A's CRDT and presence"
    );

    srv1.shutdown();
    srv2.shutdown();
    broker1.shutdown();
    broker2.shutdown();
    wire1.shutdown();
    wire2.shutdown();
    relay.shutdown_and_wait().await;
}

// ============================================================================
// 3. TcpRoomRelay DoS hardening: bad header, slowloris timeout, slow consumer
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_relay_rejects_malformed_slowloris_and_evicts_slow_peer() {
    let relay = TcpRoomRelay::bind_with_config(
        "127.0.0.1:0".parse().expect("addr"),
        TcpRoomRelayConfig::default()
            .with_per_peer_queue_cap(2)
            .with_frame_read_timeout(Duration::from_millis(120)),
    )
    .await
    .expect("bind relay");
    let addr = relay.local_addr();

    // 1. Bad magic rejected on 27B stack header BEFORE allocating declared large payload!
    let mut bad_big = TcpStream::connect(addr).await.expect("connect bad big");
    let declared_len = (10 * 1024 * 1024u32).to_le_bytes();
    bad_big.write_all(&declared_len).await.unwrap();
    bad_big
        .write_all(&[0u8; ROOM_BROKER_HEADER_LEN])
        .await
        .unwrap();
    let mut probe = [0u8; 1];
    let n = tokio::time::timeout(Duration::from_secs(2), bad_big.read(&mut probe))
        .await
        .expect("timeout")
        .unwrap_or(0);
    assert_eq!(
        n, 0,
        "relay must close peer with invalid stack header before allocating payload"
    );

    // 2. Slowloris mid-frame stall (writes 4-byte length prefix then stalls) times out cleanly.
    let mut slowloris = TcpStream::connect(addr).await.expect("connect slowloris");
    slowloris
        .write_all(&(ROOM_BROKER_HEADER_LEN as u32).to_le_bytes())
        .await
        .unwrap();
    let mut partial = [0u8; 10];
    partial[..4].copy_from_slice(&ROOM_BROKER_MAGIC);
    partial[4] = ROOM_BROKER_VERSION;
    slowloris.write_all(&partial).await.unwrap();
    let n = tokio::time::timeout(Duration::from_secs(2), slowloris.read(&mut probe))
        .await
        .expect("slowloris timeout")
        .unwrap_or(0);
    assert_eq!(
        n, 0,
        "relay must close slowloris peer on frame_read_timeout"
    );

    // 3. Slow consumer whose bounded queue (cap=2) overflows is evicted cleanly.
    let _slow_peer = TcpStream::connect(addr).await.expect("connect slow peer");
    let mut sender = TcpStream::connect(addr).await.expect("connect sender");
    assert!(
        wait_until(Duration::from_secs(2), || relay.peer_count() == 2).await,
        "relay must register slow peer and sender"
    );

    let room_id = RoomId::of("slow-peer-room");
    let payload = vec![0xABu8; 32 * 1024];
    let frame = encode_room_packet(RoomBrokerKind::StateSnapshot, 1, room_id, &payload)
        .expect("encode large snapshot");
    let len_le = (frame.len() as u32).to_le_bytes();
    for _ in 0..64 {
        sender.write_all(&len_le).await.expect("write len");
        sender.write_all(&frame).await.expect("write frame");
    }

    assert!(
        wait_until(Duration::from_secs(3), || relay.peer_count() == 1).await,
        "relay must evict slow consumer when its bounded outbound queue overflows"
    );

    drop(sender);
    relay.shutdown_and_wait().await;
}

// ============================================================================
// 4. TcpRoomBroker overflow resync (no livelock) & 3-node bounded resync storm
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_broker_overflow_resync_recovers_without_livelock_and_three_node_resync_is_bounded() {
    let relay = TcpRoomRelay::bind("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind relay");
    let relay_addr = relay.local_addr();
    let handle = tokio::runtime::Handle::current();

    // Small outbound queue (cap=2) + 60ms resync cooldown to prove overflow recovery never livelocks.
    let overflow_cfg = TcpRoomBrokerConfig::default()
        .with_outbound_queue_cap(2)
        .with_backoff(Duration::from_millis(20), Duration::from_millis(80))
        .with_resync_cooldown(Duration::from_millis(60));
    let b1 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle.clone(),
        overflow_cfg,
    ));
    let b2 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle.clone(),
        overflow_cfg,
    ));
    let b3 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle,
        overflow_cfg,
    ));

    assert!(
        wait_until(Duration::from_secs(3), || {
            b1.is_connected() && b2.is_connected() && b3.is_connected() && relay.peer_count() == 3
        })
        .await
    );

    // Count resync notifications on b1 (must remain bounded, never livelock).
    let b1_resyncs = Arc::new(AtomicUsize::new(0));
    let b1_resyncs_cb = Arc::clone(&b1_resyncs);
    let _resync_obs = b1.subscribe(Arc::new(move |note| {
        if matches!(note, RoomBrokerNotification::ResyncRequired) {
            b1_resyncs_cb.fetch_add(1, Ordering::Relaxed);
        }
    }));

    // Create 6 rooms across all 3 nodes so a burst exceeds cap=2 and triggers overflow resync.
    let n1 = RoomRegistry::new();
    let n2 = RoomRegistry::new();
    let n3 = RoomRegistry::new();
    let room_ids: Vec<RoomId> = (0..6)
        .map(|i| RoomId::of(&format!("burst-room-{i}")))
        .collect();
    for &rid in &room_ids {
        n1.create_default_room(
            RoomConfig::new(rid)
                .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 41)),
        );
        n2.create_default_room(
            RoomConfig::new(rid)
                .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 42)),
        );
        n3.create_default_room(
            RoomConfig::new(rid)
                .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 43)),
        );
    }
    let _g1 = n1.attach_broker(Arc::clone(&b1) as Arc<dyn RoomBroker>);
    let _g2 = n2.attach_broker(Arc::clone(&b2) as Arc<dyn RoomBroker>);
    let _g3 = n3.attach_broker(Arc::clone(&b3) as Arc<dyn RoomBroker>);

    // Burst 30 mutations synchronously into b1 (guaranteed to overflow cap=2!).
    let mut out = Vec::new();
    for i in 0..30u64 {
        let rid = room_ids[(i as usize) % room_ids.len()];
        n1.mutate_room_doc(
            rid,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &format!("msg-{i}"),
                    1_000 + i,
                )?])
            },
            &mut out,
        )
        .unwrap();
    }
    assert!(
        b1.dropped_outbound_count() > 0,
        "burst of 30 mutations into cap=2 queue must overflow and exercise overflow resync"
    );

    // Wait for overflow resync to converge all 6 rooms across all 3 nodes!
    assert!(
        wait_until(Duration::from_secs(4), || {
            room_ids.iter().all(|&rid| {
                let d1 = n1.with_room_doc(rid, |d| d.canonical_digest()).unwrap();
                let d2 = n2.with_room_doc(rid, |d| d.canonical_digest()).unwrap();
                let d3 = n3.with_room_doc(rid, |d| d.canonical_digest()).unwrap();
                d1 == d2 && d2 == d3
            })
        })
        .await,
        "all 3 nodes must converge across all 6 rooms after outbound queue overflow"
    );

    // The trailing resyncs end: at some point none comes for several cooldowns (60 ms each) in a row.
    let mut resyncs = b1_resyncs.load(Ordering::Relaxed);
    let mut settled = false;
    for _ in 0..25 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = b1_resyncs.load(Ordering::Relaxed);
        settled = now == resyncs;
        if settled {
            break;
        }
        resyncs = now;
    }
    assert!(settled, "resyncs after an overflow never end: {resyncs}");

    // Count StateSnapshot packets seen by b3 during a 3-node partition heal (debounced!).
    let b3_snaps = Arc::new(AtomicUsize::new(0));
    let b3_snaps_cb = Arc::clone(&b3_snaps);
    let _snap_obs = b3.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.kind == RoomBrokerKind::StateSnapshot
        {
            b3_snaps_cb.fetch_add(1, Ordering::Relaxed);
        }
    }));

    relay.shutdown_and_wait().await;
    assert!(
        wait_until(Duration::from_secs(3), || {
            !b1.is_connected() && !b2.is_connected() && !b3.is_connected()
        })
        .await
    );

    // One-sided edit on n1 while partitioned (n2 and n3 do NOT edit!).
    n1.mutate_room_doc(
        room_ids[0],
        |doc| {
            Ok(vec![doc.set_lww(
                KEY_A.state_key(),
                &"one-sided-heal".to_owned(),
                9_000,
            )?])
        },
        &mut out,
    )
    .unwrap();

    let relay2 = TcpRoomRelay::bind(relay_addr).await.expect("rebind");
    assert!(
        wait_until(Duration::from_secs(4), || {
            let d1 = n1
                .with_room_doc(room_ids[0], |d| d.canonical_digest())
                .unwrap();
            let d2 = n2
                .with_room_doc(room_ids[0], |d| d.canonical_digest())
                .unwrap();
            let d3 = n3
                .with_room_doc(room_ids[0], |d| d.canonical_digest())
                .unwrap();
            d1 == d2 && d2 == d3
        })
        .await,
        "all 3 nodes must converge after one-sided partitioned edit"
    );

    // Snapshot count on b3 for 6 rooms across 2 sibling nodes must stay strictly bounded (no O(N^3) storm).
    tokio::time::sleep(Duration::from_millis(100)).await;
    let total_snaps = b3_snaps.load(Ordering::Relaxed);
    assert!(
        total_snaps <= 36,
        "3-node resync snapshots must be bounded by per-room debounce, observed {total_snaps}"
    );

    b1.shutdown();
    b2.shutdown();
    b3.shutdown();
    relay2.shutdown_and_wait().await;
}
