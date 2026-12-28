#![cfg(not(target_arch = "wasm32"))]
//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nativeview-sync-web`:
//! - `WebSyncDriver::poll_presence_wire_into` & `poll_presence_wire` (outbound presence datagrams)
//! - `WebSyncDriver::on_datagram_bytes` & `on_reliable_bytes` (inbound `PresenceFrame` dispatch)
//! - `WebSyncDriver::tick` steady-state (presence sweep + throttled presence emit + outbound sync)
//! - `WebSyncDriver::drain_outbound_sync` steady-state (`SyncFrame` wire encoding into warm scratch)
//! - `WireStreamDeframer::push_chunk` aligned fast-path
//! - `ReconnectBackoff::next_delay_ms`

use std::hint::black_box;

use nativeview_sync::{
    AuthorityMode, PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PresenceEntryRef, PresenceOp, RoomId,
    RoomStatus, SyncBody, SyncClient, SyncFrame, encode_single_presence_into,
};
use nativeview_sync_web::{
    ActiveTransportKind, BrowserCapabilities, DriverAction, DriverIngestResult,
    PRESENCE_WIRE_BUF_LEN, ReconnectBackoff, WebSyncConfig, WebSyncDriver, WireStreamDeframer,
};
use nativeview_wire_core::{
    DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_DATAGRAMS, NV_WIRE_FLAG_DATAGRAM, NvWireChannel,
    NvWireFrame, NvWireHeader, NvWireHelloAck, NvWireKind, encode_wire_frame_into_slice,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_probe() {
    let (v, allocs) = count_allocs(|| black_box(vec![9u8; 64]));
    assert!(allocs >= 1 && v.len() == 64, "positive probe saw {allocs}");
}

#[test]
fn web_sync_driver_presence_datagram_encode_decode_and_dispatch_are_zero_alloc() {
    let room_id = RoomId::of("zero_alloc.web.presence");
    let cfg = WebSyncConfig::new("wss://example.invalid/nativeview-wire")
        .with_webtransport_url("https://example.invalid:4433/nativeview-wire")
        .with_bearer_token("tok");
    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::webtransport_and_websocket());
    let mut client = SyncClient::with_peer_id(room_id, PeerId::new(1));

    // Complete handshake so driver enters `Ready { WebTransport, datagrams_enabled: true }`.
    let tr = driver.begin_connect().expect("begin");
    assert_eq!(tr, ActiveTransportKind::WebTransport);
    let _hello = driver.on_transport_open(tr, 1_000).expect("hello");
    let ack = NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: nativeview_wire_core::WireSessionId(7),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            server_capabilities: NV_WIRE_CAP_DATAGRAMS,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .expect("encode ack");
    let res = driver
        .on_reliable_bytes(&ack, &mut client, 1_005)
        .expect("ingest ack");
    assert!(matches!(
        res,
        DriverIngestResult::HandshakeComplete {
            datagrams_enabled: true,
            ..
        }
    ));
    let _ = driver
        .drain_outbound_sync(&mut client, |_| {})
        .expect("drain join");
    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        },
    )
    .to_wire_frame(2)
    .expect("join_ack wire")
    .encode()
    .expect("join_ack encode");
    let _ = driver
        .on_reliable_bytes(&join_ack, &mut client, 1_008)
        .expect("join_ack");
    assert_eq!(client.status(), RoomStatus::Connected);

    // Seed remote peer #2 once so steady-state updates hit the pre-allocated PresenceTable slot.
    let mut p_payload = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let mut in_wire = [0u8; PRESENCE_WIRE_BUF_LEN];
    let mut out_wire = [0u8; PRESENCE_WIRE_BUF_LEN];
    let meta = b"cursor-meta";
    let seed =
        PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 2.0)), false, meta).expect("seed");
    let seed_plen =
        encode_single_presence_into(room_id, PresenceOp::Update, 1_010, seed, &mut p_payload)
            .expect("encode seed");
    let seed_wlen = encode_wire_frame_into_slice(
        NvWireHeader {
            channel: NvWireChannel::Presence,
            kind: NvWireKind::Presence,
            flags: NV_WIRE_FLAG_DATAGRAM,
            sequence: 1,
            payload_len: nativeview_wire_core::ByteLen(seed_plen as u32),
        },
        &p_payload[..seed_plen],
        &mut in_wire,
    )
    .expect("wrap seed");
    let _ = driver
        .on_datagram_bytes(&in_wire[..seed_wlen], &mut client, 1_010)
        .expect("seed peer");

    // Warm outbound presence & tick & outbound sync scratch buffers once.
    client.set_presence_meta(meta).expect("meta");
    client.set_cursor(10.0, 20.0);
    let _ = driver
        .poll_presence_wire_into(&mut client, 1_050, &mut out_wire)
        .expect("warm poll");
    driver.tick(&mut client, 1_100, |_| {}).expect("warm tick");
    client.enqueue_digest();
    let _ = driver
        .drain_outbound_sync(&mut client, |_| {})
        .expect("warm sync drain");

    let mut deframer = WireStreamDeframer::default();
    let mut backoff = ReconnectBackoff::new(250, 30_000, 42);

    // Positive probe in this test too.
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 16]));
    assert!(probe >= 1);

    let (acc, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for step in 2..=200u32 {
            let now = 2_000 + u64::from(step) * 33;
            client.set_cursor(black_box(step as f32 * 2.0), black_box(step as f32 * 1.5));
            match step % 3 {
                0 => {
                    if let Some((wlen, as_dgram)) = driver
                        .poll_presence_wire_into(&mut client, now, &mut out_wire)
                        .expect("poll into")
                    {
                        assert!(as_dgram);
                        total += wlen;
                    }
                }
                1 => {
                    if let Some((wire, as_dgram)) =
                        driver.poll_presence_wire(&mut client, now).expect("poll")
                    {
                        assert!(as_dgram);
                        total += wire.len();
                    }
                }
                _ => {
                    driver
                        .tick(&mut client, now, |act| match act {
                            DriverAction::SendDatagram(b) | DriverAction::SendReliable(b) => {
                                total += b.len();
                            }
                            _ => {}
                        })
                        .expect("tick");
                }
            }

            let entry = PresenceEntryRef::new(
                PeerId::new(2),
                step,
                Some((step as f32, step as f32 * 0.5)),
                false,
                meta,
            )
            .expect("entry");
            let plen = encode_single_presence_into(
                room_id,
                PresenceOp::Update,
                now as u32,
                entry,
                &mut p_payload,
            )
            .expect("encode presence");
            let wlen = encode_wire_frame_into_slice(
                NvWireHeader {
                    channel: NvWireChannel::Presence,
                    kind: NvWireKind::Presence,
                    flags: NV_WIRE_FLAG_DATAGRAM,
                    sequence: step,
                    payload_len: nativeview_wire_core::ByteLen(plen as u32),
                },
                &p_payload[..plen],
                &mut in_wire,
            )
            .expect("wrap presence");

            // Test both direct datagram ingest and aligned stream deframer + reliable ingest.
            if step % 2 == 0 {
                let res = driver
                    .on_datagram_bytes(black_box(&in_wire[..wlen]), &mut client, now)
                    .expect("ingest datagram");
                if let DriverIngestResult::PresenceApplied(n) = res {
                    total += n;
                }
            } else {
                let n = deframer
                    .push_chunk(black_box(&in_wire[..wlen]), |frame| {
                        let _ = driver.on_reliable_bytes(frame, &mut client, now)?;
                        Ok(())
                    })
                    .expect("deframe");
                total += n;
            }
            total = total.wrapping_add(backoff.next_delay_ms() as usize);
            if step % 16 == 0 {
                backoff.reset();
            }
        }
        total
    });
    black_box(acc);
    assert_eq!(
        allocs, 0,
        "steady-state WebSyncDriver tick + poll_presence_wire(_into) + datagram/deframer dispatch must do 0 allocs (saw {allocs})"
    );

    // Pre-enqueue 32 SyncDigest frames (outside measurement) and prove `drain_outbound_sync`
    // encodes every SyncFrame into warm scratch buffers with 0 heap allocations.
    for _ in 0..32 {
        client.enqueue_digest();
    }
    let (drained_bytes, drain_allocs) = count_allocs(|| {
        let mut bytes = 0usize;
        let sent = driver
            .drain_outbound_sync(&mut client, |wire| {
                bytes += wire.len();
            })
            .expect("drain sync");
        assert_eq!(sent, 32);
        bytes
    });
    assert!(drained_bytes > 0);
    assert_eq!(
        drain_allocs, 0,
        "steady-state WebSyncDriver::drain_outbound_sync must do 0 allocs (saw {drain_allocs})"
    );
}
