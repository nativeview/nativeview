use super::*;

// ============================================================================
// 3. Bounded Backpressure, Slow-Peer Eviction & 1-Slot WSS Presence Coalescing
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_server_bounded_backpressure_evicts_slow_peer_and_coalesces_wss_presence() {
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "bp-token",
    )
    .with_peer_outbound_cap(4)
    .with_slow_peer_timeout(Duration::from_millis(150));
    cfg.allow_plain_loopback_ws = true;

    let server = NvWireServer::bind_async(cfg).await.expect("bind");
    let mut events_rx = server.take_server_events().expect("take events");
    let ws_addr = server.wss_addr();

    // Connect a raw tokio-tungstenite client that completes Hello/HelloAck and then STOPS reading!
    let ws_url = format!("ws://127.0.0.1:{}/wire", ws_addr.port());
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws connect");

    let mut session = nativeview_wire::NvWireClientSession::new("bp-token", "stalled-ws-peer");
    let hello = session.build_hello().expect("hello");
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Binary(hello.into()))
        .await
        .expect("send hello");

    // Read HelloAck so the peer is fully registered, then STOP reading!
    let ack_msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .expect("ack timeout")
        .expect("ack item")
        .expect("ack ok");
    assert!(matches!(
        ack_msg,
        tokio_tungstenite::tungstenite::Message::Binary(_)
    ));

    let peer_sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("connected timeout")
        .expect("connected")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected, got {other:?}"),
    };

    // First test 1-slot presence coalescing while the peer is alive: blast 25 presence frames
    // rapidly so LatestBytesSlot overwrites stale frames instead of queuing 25 frames!
    for seq in 1..=25u32 {
        let pframe = NvWireFrame::new(NvWireKind::Presence, seq, vec![seq as u8; 32])
            .with_channel(NvWireChannel::Presence);
        let _ = server.send_datagram_to_peer(peer_sid, &pframe);
    }

    // Saturate the TCP send buffer + 4-slot bounded reliable channel with 64 KiB payloads so
    // `try_enqueue_reliable` hits Full, sets `needs_digest` + `needs_keyframe`, and eventually
    // evicts the stalled peer past `slow_peer_timeout` (150ms)!
    let big_delta = NvWireFrame::new(NvWireKind::CommandDelta, 1, vec![0xAB; 64 * 1024])
        .with_channel(NvWireChannel::UiScene);
    let big_sync = NvWireFrame::new(NvWireKind::CrdtDelta, 2, vec![0xCD; 64 * 1024])
        .with_channel(NvWireChannel::StateSync);
    let big_delta_bytes = Bytes::from(big_delta.encode().expect("encode delta"));
    let big_sync_bytes = Bytes::from(big_sync.encode().expect("encode sync"));

    let mut saw_backpressure = false;
    let mut saw_needs_keyframe = false;
    let mut saw_needs_digest = false;
    let deadline = Instant::now() + Duration::from_secs(3);

    // First saturate the TCP send buffer + 4-slot bounded reliable channel tightly without sleep
    // so BOTH `CommandDelta` (`needs_keyframe`) and `CrdtDelta` (`needs_digest`) deterministically
    // hit `Full` before `slow_peer_timeout` (150ms) evicts the peer.
    for _ in 0..256 {
        if let Err(NvWireTransportError::Backpressure(_)) = server.send_raw_reliable_to_peer(
            peer_sid,
            NvWireKind::CommandDelta,
            big_delta_bytes.clone(),
        ) {
            saw_backpressure = true;
            if server.peer_needs_keyframe(peer_sid) {
                saw_needs_keyframe = true;
            }
        }
        if let Err(NvWireTransportError::Backpressure(_)) = server.send_raw_reliable_to_peer(
            peer_sid,
            NvWireKind::CrdtDelta,
            big_sync_bytes.clone(),
        ) {
            saw_backpressure = true;
            if server.take_peer_needs_digest(peer_sid) {
                saw_needs_digest = true;
            }
        }
        if saw_needs_keyframe && saw_needs_digest {
            break;
        }
    }

    while Instant::now() < deadline {
        // Continue pushing `CrdtDelta` frames (not short-circuited by `needs_keyframe`) so the
        // unread TCP socket buffer actually saturates on loopback and triggers `slow_peer_timeout`.
        for _ in 0..8 {
            let _ = server.send_raw_reliable_to_peer(
                peer_sid,
                NvWireKind::CrdtDelta,
                big_sync_bytes.clone(),
            );
        }
        if server.metrics().slow_peers_evicted >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    let metrics = server.metrics();
    assert!(saw_backpressure, "expected bounded channel Backpressure error");
    assert!(
        saw_needs_keyframe && saw_needs_digest,
        "expected BOTH needs_keyframe ({saw_needs_keyframe}) AND needs_digest ({saw_needs_digest}) on bounded channel overflow"
    );
    assert!(metrics.dropped_outbound > 0, "expected dropped_outbound > 0");
    assert_eq!(
        metrics.slow_peers_evicted, 1,
        "expected stalled peer to be evicted exactly once past slow_peer_timeout"
    );

    // Wait for PeerDisconnected event after eviction.
    let mut saw_disconnected = false;
    let disc_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < disc_deadline {
        if let Ok(Some(ev)) =
            tokio::time::timeout(Duration::from_millis(200), events_rx.recv()).await
            && matches!(
                ev,
                NvWireServerEvent::PeerDisconnected { session_id } if session_id == peer_sid
            )
        {
            saw_disconnected = true;
            break;
        }
    }
    assert!(saw_disconnected, "expected PeerDisconnected after eviction");

    // Now verify 1-slot coalescing on a slow WS peer that resumes reading:
    let (mut ws2, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws2 connect");
    let mut s2 = nativeview_wire::NvWireClientSession::new("bp-token", "coalesce-ws-peer");
    ws2.send(tokio_tungstenite::tungstenite::Message::Binary(
        s2.build_hello().expect("hello2").into(),
    ))
    .await
    .expect("send hello2");
    let _ = ws2.next().await; // HelloAck
    let sid2 = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("sid2")
        .expect("sid2 ev")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected, got {other:?}"),
    };

    // Push 200 rapid presence datagrams in a tight sync loop so the single LatestBytesSlot
    // coalesces overwritten frames (`coalesced_presence > 0`) and never queues all 200!
    for seq in 1..=200u32 {
        let mut f = NvWireFrame::new(NvWireKind::Presence, seq, vec![seq as u8; 16])
            .with_channel(NvWireChannel::Presence);
        f.flags |= NV_WIRE_FLAG_DATAGRAM;
        let encoded = Bytes::from(f.encode().expect("enc"));
        let _ = server.send_raw_datagram_to_peer(sid2, encoded);
    }

    let mut received_seqs = Vec::new();
    let drain_deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < drain_deadline {
        match tokio::time::timeout(Duration::from_millis(50), ws2.next()).await {
            Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bin)))) => {
                if let Ok(frame) = NvWireFrame::decode(&bin, DEFAULT_MAX_WIRE_FRAME_BYTES)
                    && frame.kind == NvWireKind::Presence
                {
                    received_seqs.push(frame.sequence);
                    if frame.sequence == 200 {
                        break;
                    }
                }
            }
            _ => break,
        }
    }
    assert!(
        server.metrics().coalesced_presence > 0,
        "expected LatestBytesSlot to coalesce rapid WSS presence bursts"
    );
    assert!(
        received_seqs.len() < 200,
        "coalesced 1-slot mailbox must not queue all 200 stale presence frames (got {})",
        received_seqs.len()
    );
    assert_eq!(
        received_seqs.last().copied(),
        Some(200),
        "peer must receive the latest presence sequence 200"
    );

    drop(ws_stream);
    drop(ws2);
    server.shutdown();
}

