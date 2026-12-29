//! Integration tests for `nativeview-rpc-wire`'s horizontal multi-node pub/sub invalidation
//! broker (`NVIB` v1 codec, `MemoryInvalidationBroker`, `TcpInvalidationRelay`,
//! `TcpInvalidationBroker`, and live 2-node QUIC `WireRpcServer` + `QueryClient` fanout &
//! partition-recovery resync).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_query::{QueryClient, QueryOptions};
use nativeview_rpc::{call, procedures, Tag64};
use nativeview_rpc_wire::{
    attach_query_client, encode_broker_event_into, with_encoded_broker_event, BrokerEventView,
    CatchUpOutcome, InvalidationBroker, MemoryInvalidationBroker, TagInvalidationHub,
    TagInvalidationHubConfig, TcpBrokerConfig, TcpInvalidationBroker, TcpInvalidationRelay,
    WireCodecError, WireRpcServer, WireRpcServerConfig, WireTransport, WireTransportConfig,
    MAX_PUSH_INVALIDATE_TAGS, NVIB_FLAG_INVALIDATE_ALL, NVIB_HEADER_SIZE, NVIB_MAGIC, NVIB_VERSION,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nativeview_wire::{
    generate_bearer_token, NvWireClient, NvWireClientConfig, NvWireServer, NvWireServerConfig,
};

procedures! {
    query GetVersion = "cluster.v1.State/GetVersion" (()) -> u64, (),
        tags |_req, sink| { sink.push(Tag64::of("cluster.version")); };
    action BumpVersion = "cluster.v1.State/BumpVersion" (()) -> u64, (),
        invalidates |_req, sink| { sink.push(Tag64::of("cluster.version")); };
}

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pred()
}

#[test]
fn nvib_v1_codec_roundtrip_spill_degradation_and_adversarial_rejection() {
    let tags_small = [Tag64::of("a"), Tag64::keyed("issue", 42), Tag64::of("z")];
    let mut buf = Vec::new();
    encode_broker_event_into(77, 19, false, &tags_small, &mut buf).expect("encode");
    assert_eq!(buf.len(), NVIB_HEADER_SIZE + tags_small.len() * 8);
    let view = BrokerEventView::decode(&buf).expect("decode");
    assert_eq!(view.origin_node_id, 77);
    assert_eq!(view.origin_seq, 19);
    assert!(!view.invalidate_all);
    assert_eq!(view.tags().collect::<Vec<_>>(), tags_small);

    // Stack-buffered fast path (29 tags == 256 bytes) & heap spill (40 tags == 344 bytes).
    let tags_29: Vec<Tag64> = (0..29u64).map(|i| Tag64::keyed("t", i)).collect();
    with_encoded_broker_event(88, 5, false, &tags_29, |pkt| {
        assert_eq!(pkt.len(), 256);
        let decoded = BrokerEventView::decode(pkt).expect("decode 29");
        assert_eq!(decoded.tag_count(), 29);
    })
    .expect("stack encode");

    let tags_40: Vec<Tag64> = (0..40u64).map(|i| Tag64::keyed("t", i)).collect();
    with_encoded_broker_event(88, 6, false, &tags_40, |pkt| {
        assert_eq!(pkt.len(), NVIB_HEADER_SIZE + 40 * 8);
        let decoded = BrokerEventView::decode(pkt).expect("decode 40");
        assert_eq!(decoded.tags().collect::<Vec<_>>(), tags_40);
    })
    .expect("heap spill encode");

    // > MAX_PUSH_INVALIDATE_TAGS degrades cleanly to INVALIDATE_ALL instead of dropping.
    let overflow: Vec<Tag64> = (0..(MAX_PUSH_INVALIDATE_TAGS as u64 + 5))
        .map(|i| Tag64::keyed("big", i))
        .collect();
    encode_broker_event_into(99, 7, false, &overflow, &mut buf).expect("overflow degrades");
    let view_all = BrokerEventView::decode(&buf).expect("decode wildcard");
    assert!(view_all.invalidate_all);
    assert_eq!(view_all.tag_count(), 0);

    // Adversarial rejection matrix.
    assert!(matches!(
        BrokerEventView::decode(&buf[..NVIB_HEADER_SIZE - 1]),
        Err(WireCodecError::Codec(nativeview_codec::CodecError::Truncated { .. }))
    ));
    let mut bad_magic = buf.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        BrokerEventView::decode(&bad_magic),
        Err(WireCodecError::Codec(nativeview_codec::CodecError::BadMagic))
    );

    let mut bad_ver = buf.clone();
    bad_ver[4] = NVIB_VERSION + 1;
    assert_eq!(
        BrokerEventView::decode(&bad_ver),
        Err(WireCodecError::Codec(nativeview_codec::CodecError::BadVersion(2)))
    );

    let mut bad_flags = buf.clone();
    bad_flags[5] = NVIB_FLAG_INVALIDATE_ALL | 0x02;
    assert_eq!(
        BrokerEventView::decode(&bad_flags),
        Err(WireCodecError::UnsupportedFlags(bad_flags[5]))
    );

    let mut zero_origin = buf.clone();
    zero_origin[8..16].copy_from_slice(&0u64.to_le_bytes());
    assert!(BrokerEventView::decode(&zero_origin).is_err());

    // Wildcard flag + non-zero tag count must be rejected.
    let mut all_with_tags = vec![0u8; NVIB_HEADER_SIZE + 8];
    all_with_tags[0..4].copy_from_slice(&NVIB_MAGIC);
    all_with_tags[4] = NVIB_VERSION;
    all_with_tags[5] = NVIB_FLAG_INVALIDATE_ALL;
    all_with_tags[6..8].copy_from_slice(&1u16.to_le_bytes());
    all_with_tags[8..16].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        BrokerEventView::decode(&all_with_tags),
        Err(WireCodecError::TagsWithInvalidateAll)
    );

    // Trailing garbage rejected.
    let mut trailing = buf.clone();
    trailing.push(0xFF);
    assert_eq!(
        BrokerEventView::decode(&trailing),
        Err(WireCodecError::Codec(nativeview_codec::CodecError::TrailingBytes(1)))
    );
}

#[test]
fn memory_broker_fans_out_across_three_hubs_suppresses_echo_and_resyncs() {
    let broker = Arc::new(MemoryInvalidationBroker::new());
    let hub_a = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let hub_b = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let hub_c = TagInvalidationHub::new(TagInvalidationHubConfig::default());

    let tag = Tag64::of("issues.list");
    for hub in [&hub_a, &hub_b, &hub_c] {
        hub.on_peer_connected(1, "tok".into());
        assert_eq!(hub.subscribe(1, [tag]), 1);
    }

    let _ga = hub_a.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
    let gb = hub_b.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
    let _gc = hub_c.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
    assert_eq!(broker.subscriber_count(), 3);

    // Publish on Hub A -> Hub B and Hub C each advance by 1; Hub A does NOT echo to itself.
    let stats = hub_a.publish(&[tag], false, None);
    assert_eq!(stats.seq, 1);
    assert_eq!(hub_a.current_seq(), 1, "self-echo must not double-publish");
    assert_eq!(hub_b.current_seq(), 1);
    assert_eq!(hub_c.current_seq(), 1);

    // Catch-up ring on Hub B recorded the exact tag published by Hub A.
    let catchup = hub_b.sync_peer(1, [tag], false, hub_b.server_epoch(), 0);
    assert_eq!(
        catchup,
        CatchUpOutcome::MissedTags {
            server_epoch: hub_b.server_epoch(),
            seq: 1,
            tags: vec![tag],
        }
    );

    // Drop Hub B's guard -> Hub B unsubscribes cleanly while Hub C keeps receiving.
    drop(gb);
    assert_eq!(broker.subscriber_count(), 2);
    hub_a.publish(&[tag], false, None);
    assert_eq!(hub_a.current_seq(), 2);
    assert_eq!(hub_b.current_seq(), 1);
    assert_eq!(hub_c.current_seq(), 2);

    // Re-attaching a new guard on Hub A supersedes the old guard cleanly (no double-apply).
    let _ga2 = hub_a.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
    hub_c.publish(&[tag], false, None);
    assert_eq!(hub_a.current_seq(), 3, "superseded guard must be a no-op");
    assert_eq!(hub_c.current_seq(), 3);

    // Partition recovery emits fail-closed INVALIDATE_ALL across active hubs.
    let seq_before = hub_c.current_seq();
    broker.trigger_resync_all();
    assert_eq!(hub_c.current_seq(), seq_before + 1);
    assert_eq!(
        hub_c.sync_peer(1, [tag], false, hub_c.server_epoch(), seq_before),
        CatchUpOutcome::InvalidateAll {
            server_epoch: hub_c.server_epoch(),
            seq: seq_before + 1,
        }
    );
}

fn build_cluster_server(shared_version: Arc<AtomicU64>) -> Server<Arc<AtomicU64>, (), AnonymousAuth> {
    let mut reg = RpcRegistry::<Arc<AtomicU64>, ()>::builder();
    reg.register::<GetVersion, _, _>(|cx: Cx<Arc<AtomicU64>, ()>, (): ()| async move {
        Ok(cx.state.load(Ordering::Acquire))
    });
    reg.register::<BumpVersion, _, _>(|cx: Cx<Arc<AtomicU64>, ()>, (): ()| async move {
        Ok(cx.state.fetch_add(1, Ordering::AcqRel) + 1)
    });
    Server::new(
        shared_version,
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default(),
    )
}

#[tokio::test]
async fn live_two_node_tcp_broker_invalidates_remote_quic_client_and_resyncs_on_relay_restart() {
    let relay = TcpInvalidationRelay::bind("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind tcp relay");
    let relay_addr = relay.local_addr();

    let broker_a = Arc::new(TcpInvalidationBroker::connect_with_config(
        relay_addr,
        TcpBrokerConfig {
            initial_backoff: Duration::from_millis(15),
            max_backoff: Duration::from_millis(60),
            ..TcpBrokerConfig::default()
        },
    ));
    let broker_b = Arc::new(TcpInvalidationBroker::connect_with_config(
        relay_addr,
        TcpBrokerConfig {
            initial_backoff: Duration::from_millis(15),
            max_backoff: Duration::from_millis(60),
            ..TcpBrokerConfig::default()
        },
    ));
    assert!(
        wait_until(Duration::from_secs(3), || {
            broker_a.is_connected() && broker_b.is_connected() && relay.peer_count() == 2
        })
        .await,
        "both TCP brokers must connect to relay"
    );

    let shared_db_version = Arc::new(AtomicU64::new(1));
    let token_a = generate_bearer_token();
    let token_b = generate_bearer_token();

    let loopback: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    let wire_a = NvWireServer::bind_async(NvWireServerConfig::new(
        loopback,
        loopback,
        token_a.clone(),
    ))
    .await
    .expect("bind wire node A");
    let wire_b = NvWireServer::bind_async(NvWireServerConfig::new(
        loopback,
        loopback,
        token_b.clone(),
    ))
    .await
    .expect("bind wire node B");

    let rpc_a = WireRpcServer::attach(
        &wire_a,
        build_cluster_server(Arc::clone(&shared_db_version)),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc A");
    let rpc_b = WireRpcServer::attach(
        &wire_b,
        build_cluster_server(Arc::clone(&shared_db_version)),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc B");

    let _guard_a = rpc_a
        .hub()
        .attach_broker(Arc::clone(&broker_a) as Arc<dyn InvalidationBroker>);
    let _guard_b = rpc_b
        .hub()
        .attach_broker(Arc::clone(&broker_b) as Arc<dyn InvalidationBroker>);

    // Client A connects to Node A; Client B connects to Node B with QueryClient + invalidation bridge.
    let cfg_a = NvWireClientConfig::new(token_a, "client-a").with_cert_sha256(wire_a.cert_sha256());
    let client_a = NvWireClient::connect_quic(wire_a.quic_addr(), &cfg_a)
        .await
        .expect("connect client A");
    let transport_a =
        WireTransport::from_owned_wire_client(client_a, WireTransportConfig::default())
            .expect("transport A");

    let cfg_b = NvWireClientConfig::new(token_b, "client-b").with_cert_sha256(wire_b.cert_sha256());
    let client_b = NvWireClient::connect_quic(wire_b.quic_addr(), &cfg_b)
        .await
        .expect("connect client B");
    let transport_b =
        WireTransport::from_owned_wire_client(client_b, WireTransportConfig::default())
            .expect("transport B");

    let qc_b = QueryClient::new(transport_b.clone());
    let _bridge_b = attach_query_client(&transport_b, qc_b.clone()).expect("attach bridge B");

    let handle_b = qc_b
        .subscribe::<GetVersion>(&(), QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe B");
    qc_b.fetch_handle::<GetVersion>(handle_b)
        .await
        .expect("initial fetch B");
    assert_eq!(qc_b.read::<GetVersion>(handle_b).data.as_deref(), Some(&1));
    assert!(!qc_b.read::<GetVersion>(handle_b).is_stale);

    assert!(
        wait_until(Duration::from_secs(3), || rpc_b.hub().live_edge_count() >= 1).await,
        "Node B hub must register Client B's tag subscription"
    );

    // Client A mutates on Node A -> Node A publishes over TCP relay -> Node B invalidates Client B!
    let bumped = call::<BumpVersion>(&transport_a, &())
        .await
        .expect("bump on node A");
    assert_eq!(bumped.value, 2);

    assert!(
        wait_until(Duration::from_secs(3), || {
            qc_b.read::<GetVersion>(handle_b).is_stale
        })
        .await,
        "Client B on Node B must receive live cross-node Tag64 invalidation from Node A"
    );

    // Refetch on Client B observes the updated value and clears staleness.
    qc_b.fetch_handle::<GetVersion>(handle_b)
        .await
        .expect("refetch B");
    assert_eq!(qc_b.read::<GetVersion>(handle_b).data.as_deref(), Some(&2));
    assert!(!qc_b.read::<GetVersion>(handle_b).is_stale);

    // Partition & relay restart -> reconnect triggers fail-closed INVALIDATE_ALL on Client B!
    let seq_b_before_restart = rpc_b.hub().current_seq();
    drop(relay);
    assert!(
        wait_until(Duration::from_secs(3), || !broker_b.is_connected()).await,
        "broker B must notice relay shutdown"
    );
    let _relay_restarted = TcpInvalidationRelay::bind(relay_addr)
        .await
        .expect("rebind tcp relay on same port");
    assert!(
        wait_until(Duration::from_secs(3), || {
            broker_b.is_connected()
                && broker_b.reconnect_count() >= 1
                && rpc_b.hub().current_seq() > seq_b_before_restart
                && qc_b.read::<GetVersion>(handle_b).is_stale
        })
        .await,
        "broker reconnect must emit fail-closed ResyncRequired -> INVALIDATE_ALL to Client B"
    );

    drop(_bridge_b);
    drop(transport_a);
    drop(transport_b);
    rpc_a.shutdown();
    rpc_b.shutdown();
    wire_a.shutdown();
    wire_b.shutdown();
}

#[tokio::test]
async fn tcp_relay_bidirectional_burst_malformed_eviction_and_max_peers_cap() {
    use tokio::io::AsyncWriteExt as _;

    let relay = TcpInvalidationRelay::bind_with_config(
        "127.0.0.1:0".parse().unwrap(),
        nativeview_rpc_wire::broker::tcp::TcpRelayConfig {
            max_peers: 2,
            ..Default::default()
        },
    )
    .await
    .expect("bind bounded tcp relay");
    let addr = relay.local_addr();

    let broker_a = Arc::new(TcpInvalidationBroker::connect(addr));
    let broker_b = Arc::new(TcpInvalidationBroker::connect(addr));
    assert!(
        wait_until(Duration::from_secs(3), || {
            broker_a.is_connected() && broker_b.is_connected() && relay.peer_count() == 2
        })
        .await
    );

    // 1. Third connection beyond `max_peers = 2` is rejected cleanly without inflating peer_count.
    let extra = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(relay.peer_count(), 2);
    drop(extra);

    // 2. Simultaneous bidirectional burst across Node A <-> Node B proves cancel-safe split
    //    read/write framing (zero TCP stream desynchronization under concurrent traffic).
    let hub_a = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let hub_b = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let _ga = hub_a.attach_broker(Arc::clone(&broker_a) as Arc<dyn InvalidationBroker>);
    let _gb = hub_b.attach_broker(Arc::clone(&broker_b) as Arc<dyn InvalidationBroker>);

    const BURST: u64 = 64;
    let ta = tokio::spawn({
        let hub_a = Arc::clone(&hub_a);
        async move {
            for i in 0..BURST {
                hub_a.publish(&[Tag64::keyed("from_a", i)], false, None);
                tokio::task::yield_now().await;
            }
        }
    });
    let tb = tokio::spawn({
        let hub_b = Arc::clone(&hub_b);
        async move {
            for i in 0..BURST {
                hub_b.publish(&[Tag64::keyed("from_b", i)], false, None);
                tokio::task::yield_now().await;
            }
        }
    });
    ta.await.unwrap();
    tb.await.unwrap();

    assert!(
        wait_until(Duration::from_secs(3), || {
            hub_a.current_seq() >= BURST * 2 && hub_b.current_seq() >= BURST * 2
        })
        .await,
        "bidirectional burst must deliver all {} invalidations to both hubs without desync (a={}, b={})",
        BURST * 2,
        hub_a.current_seq(),
        hub_b.current_seq()
    );

    // 3. Malformed NVIB peer is evicted cleanly by the relay.
    drop(_gb);
    drop(broker_b);
    assert!(wait_until(Duration::from_secs(2), || relay.peer_count() == 1).await);

    let mut bad_peer = tokio::net::TcpStream::connect(addr).await.unwrap();
    assert!(wait_until(Duration::from_secs(2), || relay.peer_count() == 2).await);
    // Send valid 4-byte length prefix (24) followed by invalid NVIB magic bytes.
    bad_peer.write_all(&24u32.to_le_bytes()).await.unwrap();
    bad_peer.write_all(b"NOPE01234567890123456789").await.unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || relay.peer_count() == 1).await,
        "relay must evict peer sending malformed NVIB frame"
    );

    relay.shutdown();
    assert_eq!(relay.peer_count(), 0);
}

#[test]
fn broker_subscribers_overflow_spill_and_reentrant_callback_safety() {
    use std::sync::Mutex;
    use nativeview_rpc_wire::{BrokerNotification, BrokerSubscription};

    let broker = Arc::new(MemoryInvalidationBroker::new());
    let tags = [Tag64::of("spill.tag")];

    // 1. Overflow spill (> 8 inline slots): all 12 subscribers receive packets & resyncs.
    let hits = Arc::new(AtomicU64::new(0));
    let mut guards: Vec<BrokerSubscription> = (0..12)
        .map(|_| {
            let hits = Arc::clone(&hits);
            broker.subscribe(Arc::new(move |note| match note {
                BrokerNotification::Invalidate(ev) => {
                    hits.fetch_add(ev.origin_seq, Ordering::Relaxed);
                }
                BrokerNotification::ResyncRequired => {
                    hits.fetch_add(100, Ordering::Relaxed);
                }
            }))
        })
        .collect();
    assert_eq!(broker.subscriber_count(), 12);

    with_encoded_broker_event(1, 3, false, &tags, |pkt| broker.publish_packet(pkt))
        .expect("encode");
    assert_eq!(hits.load(Ordering::Relaxed), 12 * 3);

    // Dropping 5 subscribers shrinks back to 7 (<= 8 inline fast path).
    guards.truncate(7);
    assert_eq!(broker.subscriber_count(), 7);
    with_encoded_broker_event(1, 2, false, &tags, |pkt| broker.publish_packet(pkt))
        .expect("encode");
    assert_eq!(hits.load(Ordering::Relaxed), 12 * 3 + 7 * 2);
    drop(guards);
    assert_eq!(broker.subscriber_count(), 0);

    // 2. Reentrant `subscribe()` and `drop(guard)` inside a live `BrokerCallback` must NOT
    //    deadlock and must take effect cleanly on the following publish.
    let first_guard: Arc<Mutex<Option<BrokerSubscription>>> = Arc::new(Mutex::new(None));
    let dynamic_guard: Arc<Mutex<Option<BrokerSubscription>>> = Arc::new(Mutex::new(None));
    let first_hits = Arc::new(AtomicU64::new(0));
    let dynamic_hits = Arc::new(AtomicU64::new(0));

    let g1 = broker.subscribe(Arc::new({
        let broker = Arc::clone(&broker);
        let first_guard = Arc::clone(&first_guard);
        let dynamic_guard = Arc::clone(&dynamic_guard);
        let first_hits = Arc::clone(&first_hits);
        let dynamic_hits = Arc::clone(&dynamic_hits);
        move |_note| {
            first_hits.fetch_add(1, Ordering::Relaxed);
            // Reentrantly unsubscribe self and subscribe a new callback while dispatch is running.
            let _ = first_guard.lock().unwrap_or_else(|e| e.into_inner()).take();
            let dh = Arc::clone(&dynamic_hits);
            let g2 = broker.subscribe(Arc::new(move |_note| {
                dh.fetch_add(1, Ordering::Relaxed);
            }));
            *dynamic_guard.lock().unwrap_or_else(|e| e.into_inner()) = Some(g2);
        }
    }));
    *first_guard.lock().unwrap_or_else(|e| e.into_inner()) = Some(g1);

    with_encoded_broker_event(1, 1, false, &tags, |pkt| broker.publish_packet(pkt))
        .expect("encode 1");
    assert_eq!(first_hits.load(Ordering::Relaxed), 1);
    assert_eq!(dynamic_hits.load(Ordering::Relaxed), 0);
    assert_eq!(broker.subscriber_count(), 1);

    with_encoded_broker_event(1, 2, false, &tags, |pkt| broker.publish_packet(pkt))
        .expect("encode 2");
    assert_eq!(first_hits.load(Ordering::Relaxed), 1);
    assert_eq!(dynamic_hits.load(Ordering::Relaxed), 1);

    drop(dynamic_guard.lock().unwrap_or_else(|e| e.into_inner()).take());
    assert_eq!(broker.subscriber_count(), 0);
}
