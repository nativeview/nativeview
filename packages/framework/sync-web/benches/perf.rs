//! Criterion micro-benchmarks for `nativeview-sync-web`:
//! - Outbound `WebSyncDriver` presence datagram framing (`poll_presence_wire_into`)
//! - Inbound `WebSyncDriver` presence datagram dispatch (`on_datagram_bytes`)
//! - Outbound & inbound `SyncFrame` framing latency
//! - `WireStreamDeframer` aligned multi-frame throughput

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_sync::{
        CrdtRecord, CrdtValue, HlcTimestamp, NvCrdtDelta, OpId, PRESENCE_SINGLE_UPDATE_BUF_LEN,
        PeerId, PresenceEntryRef, PresenceOp, RoomId, StateKey, SyncBody, SyncClient, SyncFrame,
        VersionVector, encode_single_presence_into,
    };
    use nativeview_sync_web::{
        BrowserCapabilities, PRESENCE_WIRE_BUF_LEN, WebSyncConfig, WebSyncDriver,
        WireStreamDeframer,
    };
    use nativeview_wire_core::{
        ByteLen, DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_DATAGRAMS, NV_WIRE_FLAG_DATAGRAM,
        NvWireChannel, NvWireFrame, NvWireHeader, NvWireHelloAck, NvWireKind, WireSessionId,
        encode_wire_frame_into_slice,
    };

    fn ready_driver(room_id: RoomId, peer: PeerId) -> (WebSyncDriver, SyncClient) {
        let cfg = WebSyncConfig::new("wss://bench.invalid/nativeview-wire")
            .with_webtransport_url("https://bench.invalid:4433/nativeview-wire");
        let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::webtransport_and_websocket());
        let mut client = SyncClient::with_peer_id(room_id, peer);
        let tr = driver.begin_connect().expect("begin");
        let _ = driver.on_transport_open(tr, 1_000).expect("open");
        let ack = NvWireFrame::new(
            NvWireKind::HelloAck,
            1,
            NvWireHelloAck {
                session_id: WireSessionId(1),
                schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
                server_capabilities: NV_WIRE_CAP_DATAGRAMS,
            }
            .encode()
            .to_vec(),
        )
        .encode()
        .expect("ack");
        let _ = driver
            .on_reliable_bytes(&ack, &mut client, 1_005)
            .expect("ready");
        let _ = driver
            .drain_outbound_sync(&mut client, |_| {})
            .expect("drain join");
        let join_ack = SyncFrame::new(
            room_id,
            SyncBody::JoinAck {
                role: nativeview_sync::PeerRole::CrdtPeer,
                authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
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
        .expect("join ack wire")
        .encode()
        .expect("encode join ack");
        let _ = driver
            .on_reliable_bytes(&join_ack, &mut client, 1_010)
            .expect("join ack");
        (driver, client)
    }

    fn bench_sync_web_hot_paths(c: &mut Criterion) {
        let room_id = RoomId::of("bench.sync_web");
        let (mut driver, mut client) = ready_driver(room_id, PeerId::new(1));
        client.set_presence_meta(b"bench-peer-meta").expect("meta");

        let mut out_wire = [0u8; PRESENCE_WIRE_BUF_LEN];
        let mut tx_step = 1u32;
        c.bench_function("sync_web_outbound_presence_datagram", |b| {
            b.iter(|| {
                tx_step = tx_step.wrapping_add(1);
                let now = 10_000 + u64::from(tx_step) * 33;
                client.set_cursor(black_box(tx_step as f32), black_box(tx_step as f32 * 0.5));
                let n = driver
                    .poll_presence_wire_into(&mut client, now, &mut out_wire)
                    .expect("poll")
                    .map_or(0, |(len, _)| len);
                black_box(n)
            });
        });

        let mut p_payload = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let mut in_wire = [0u8; PRESENCE_WIRE_BUF_LEN];
        let mut rx_step = 1u32;
        c.bench_function("sync_web_inbound_presence_datagram", |b| {
            b.iter(|| {
                rx_step = rx_step.wrapping_add(1);
                let now = 20_000 + u64::from(rx_step) * 33;
                let entry = PresenceEntryRef::new(
                    PeerId::new(2),
                    rx_step,
                    Some((rx_step as f32 * 2.0, rx_step as f32)),
                    false,
                    b"peer2",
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
                        sequence: rx_step,
                        payload_len: ByteLen(plen as u32),
                    },
                    &p_payload[..plen],
                    &mut in_wire,
                )
                .expect("wrap");
                let res = driver
                    .on_datagram_bytes(black_box(&in_wire[..wlen]), &mut client, now)
                    .expect("dispatch");
                black_box(res)
            });
        });

        let hot_key = StateKey::of("bench.sync_web.lww");
        let mut sync_step = 0u64;
        c.bench_function("sync_web_outbound_sync_delta_frame", |b| {
            b.iter(|| {
                sync_step = sync_step.wrapping_add(1);
                let now = 30_000 + sync_step;
                let op = client
                    .set_lww(black_box(hot_key), &black_box(sync_step), now)
                    .expect("set lww");
                let mut total_bytes = 0usize;
                let _ = driver
                    .drain_outbound_sync(&mut client, |bytes| {
                        total_bytes += bytes.len();
                    })
                    .expect("drain");
                if (sync_step & 63) == 0 {
                    let _ = client.handle_sync_frame(
                        SyncFrame::new(
                            room_id,
                            SyncBody::SyncAck {
                                peer_id: op.peer,
                                acked_seq: op.seq,
                            },
                        ),
                        now,
                    );
                }
                black_box(total_bytes)
            });
        });

        let (mut rx_driver, mut rx_client) = ready_driver(room_id, PeerId::new(3));
        let mut remote_seq = 0u64;
        let mut remote_buf = Vec::with_capacity(256);
        c.bench_function("sync_web_inbound_sync_delta_frame", |b| {
            b.iter(|| {
                remote_seq = remote_seq.wrapping_add(1);
                let now = 40_000 + remote_seq;
                let rec = CrdtRecord::LwwSet {
                    namespace: 0,
                    entity_id: hot_key.raw(),
                    field_id: 0,
                    op_id: OpId::new(PeerId::new(4), remote_seq),
                    timestamp: HlcTimestamp::new(now, 0, 4),
                    value: CrdtValue::U64(remote_seq),
                };
                let mut vv = VersionVector::new();
                vv.set_max(PeerId::new(4), remote_seq);
                let sf = SyncFrame::new(
                    room_id,
                    SyncBody::SyncDelta {
                        room_epoch: 1,
                        delta: NvCrdtDelta::new(PeerId::new(4), vv, vec![rec]),
                    },
                );
                let wf = sf.to_wire_frame(remote_seq as u32).expect("wf");
                wf.encode_into(&mut remote_buf).expect("encode wf");
                let res = rx_driver
                    .on_reliable_bytes(black_box(&remote_buf), &mut rx_client, now)
                    .expect("rx delta");
                black_box(res)
            });
        });

        let mut deframer = WireStreamDeframer::default();
        let entry = PresenceEntryRef::new(PeerId::new(2), 99, Some((1.0, 2.0)), false, b"p2")
            .expect("entry");
        let plen =
            encode_single_presence_into(room_id, PresenceOp::Update, 1_000, entry, &mut p_payload)
                .expect("encode");
        let wlen = encode_wire_frame_into_slice(
            NvWireHeader {
                channel: NvWireChannel::Presence,
                kind: NvWireKind::Presence,
                flags: NV_WIRE_FLAG_DATAGRAM,
                sequence: 99,
                payload_len: ByteLen(plen as u32),
            },
            &p_payload[..plen],
            &mut in_wire,
        )
        .expect("wrap");
        let mut batch = Vec::with_capacity(wlen * 8);
        for _ in 0..8 {
            batch.extend_from_slice(&in_wire[..wlen]);
        }
        c.bench_function("sync_web_deframer_8_frames", |b| {
            b.iter(|| {
                let mut bytes_seen = 0usize;
                let n = deframer
                    .push_chunk(black_box(&batch), |f| {
                        bytes_seen += f.len();
                        Ok(())
                    })
                    .expect("deframe 8");
                black_box((n, bytes_seen))
            });
        });
    }

    criterion_group!(benches, bench_sync_web_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
