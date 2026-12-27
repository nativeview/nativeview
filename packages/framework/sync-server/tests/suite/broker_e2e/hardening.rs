use super::*;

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
        )
        .expect("create room");
        n2.create_default_room(
            RoomConfig::new(rid)
                .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 42)),
        )
        .expect("create room");
        n3.create_default_room(
            RoomConfig::new(rid)
                .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 43)),
        )
        .expect("create room");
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

    // Let the final room's trailing ResyncRequest settle, then verify zero livelock across
    // multiple resync cooldown windows (3 x 60ms = 180ms).
    tokio::time::sleep(Duration::from_millis(80)).await;
    let resyncs_settled = b1_resyncs.load(Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert_eq!(
        b1_resyncs.load(Ordering::Relaxed),
        resyncs_settled,
        "overflow resync must settle cleanly with zero livelock"
    );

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
