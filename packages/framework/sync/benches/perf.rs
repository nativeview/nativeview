#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_sync::{
        MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES, ManualSyncRandom, NvCrdtDelta,
        PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META, PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId,
        PeerRole, PresenceEntryHeader, PresenceEntryRef, PresenceFrameHeader, PresenceFrameView,
        PresenceOp, PresenceTable, PresenceTickScratch, Room, RoomConfig, RoomId, SessionId,
        StateKey, SyncBody, SyncDoc, SyncFrame, VersionVector, encode_presence_frame_into,
        encode_single_presence_into,
    };

    fn bench_presence_frames(c: &mut Criterion) {
        let room = RoomId::of("bench.presence");
        let entry1 = PresenceEntryRef::new(PeerId::new(1), 42, Some((128.5, 64.25)), false, &[])
            .expect("single cursor entry");
        let mut single_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let single_len =
            encode_single_presence_into(room, PresenceOp::Update, 1_000, entry1, &mut single_buf)
                .expect("encode 1 peer");

        c.bench_function("presence_frame_1_peer_encode", |b| {
            let mut dst = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
            b.iter(|| {
                let n = encode_single_presence_into(
                    black_box(room),
                    PresenceOp::Update,
                    1_000,
                    black_box(entry1),
                    &mut dst,
                )
                .expect("encode");
                black_box(n)
            });
        });

        c.bench_function("presence_frame_1_peer_decode", |b| {
            let slice = &single_buf[..single_len];
            b.iter(|| {
                let view = PresenceFrameView::decode(black_box(slice)).expect("decode");
                let mut acc = 0u32;
                for e in view.entries() {
                    acc = acc.wrapping_add(e.header.seq);
                }
                black_box(acc)
            });
        });

        let entries32: Vec<PresenceEntryRef<'_>> = (1..=32u64)
            .map(|i| {
                PresenceEntryRef::new(
                    PeerId::new(i),
                    i as u32,
                    Some((i as f32 * 5.0, i as f32 * 3.0)),
                    false,
                    &[],
                )
                .expect("entry32")
            })
            .collect();
        let hdr32 = PresenceFrameHeader::new(PresenceOp::Update, 32, room, 2_000);
        let mut batch_buf = [0u8; MAX_PRESENCE_FRAME_BYTES];
        let batch_len =
            encode_presence_frame_into(hdr32, &entries32, &mut batch_buf).expect("encode 32 peers");

        c.bench_function("presence_frame_32_peers_encode", |b| {
            let mut dst = [0u8; MAX_PRESENCE_FRAME_BYTES];
            b.iter(|| {
                let n =
                    encode_presence_frame_into(black_box(hdr32), black_box(&entries32), &mut dst)
                        .expect("encode 32");
                black_box(n)
            });
        });

        c.bench_function("presence_frame_32_peers_decode", |b| {
            let slice = &batch_buf[..batch_len];
            b.iter(|| {
                let view = PresenceFrameView::decode(black_box(slice)).expect("decode 32");
                let mut acc = 0u32;
                for e in view.entries() {
                    acc = acc.wrapping_add(e.header.seq);
                }
                black_box(acc)
            });
        });
    }

    fn bench_presence_table_256_tick(c: &mut Criterion) {
        let room = RoomId::of("bench.table256");
        let mut table = PresenceTable::new(256, 15_000);
        let mut scratch = PresenceTickScratch::with_capacity(256);
        for i in 1..=256u32 {
            let entry = PresenceEntryRef {
                header: PresenceEntryHeader {
                    peer_id: PeerId::new(u64::from(i)),
                    seq: 1,
                    cursor_x_bits: (i as f32).to_bits(),
                    cursor_y_bits: (i as f32).to_bits(),
                    flags: PRESENCE_FLAG_HAS_CURSOR,
                    meta_len: 0,
                },
                meta: &[],
            };
            table
                .ingest_update(SessionId::new(i), entry, 1_000)
                .expect("seed 256");
        }
        let _ = table
            .flush_dirty_frames_into(room, 1_000, &mut scratch)
            .expect("warm flush");

        let mut seq = 2u32;
        c.bench_function("presence_table_256_peers_30hz_tick", |b| {
            b.iter(|| {
                seq = seq.wrapping_add(1);
                let now = 2_000 + u64::from(seq) * 33;
                for i in 1..=256u32 {
                    let entry = PresenceEntryRef {
                        header: PresenceEntryHeader {
                            peer_id: PeerId::new(u64::from(i)),
                            seq,
                            cursor_x_bits: (seq as f32 + i as f32).to_bits(),
                            cursor_y_bits: (seq as f32 * 0.5).to_bits(),
                            flags: PRESENCE_FLAG_HAS_CURSOR,
                            meta_len: 0,
                        },
                        meta: &[],
                    };
                    let _ = table
                        .ingest_update(SessionId::new(i), black_box(entry), now)
                        .expect("update");
                }
                let frames = table
                    .flush_dirty_frames_into(black_box(room), now as u32, &mut scratch)
                    .expect("flush 256");
                black_box(frames)
            });
        });

        let mut meta_table = PresenceTable::new(256, 15_000);
        let mut meta_scratch = PresenceTickScratch::with_capacity(256);
        let full_meta = [0xCDu8; MAX_PRESENCE_PAYLOAD_BYTES];
        for i in 1..=256u32 {
            let entry = PresenceEntryRef {
                header: PresenceEntryHeader {
                    peer_id: PeerId::new(u64::from(i)),
                    seq: 1,
                    cursor_x_bits: (i as f32).to_bits(),
                    cursor_y_bits: (i as f32).to_bits(),
                    flags: PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META,
                    meta_len: MAX_PRESENCE_PAYLOAD_BYTES as u16,
                },
                meta: &full_meta,
            };
            meta_table
                .ingest_update(SessionId::new(i), entry, 1_000)
                .expect("seed 256x256");
        }
        let _ = meta_table
            .flush_dirty_frames_into(room, 1_000, &mut meta_scratch)
            .expect("warm 256x256");

        let mut meta_seq = 2u32;
        c.bench_function("presence_table_256_peers_256b_meta_30hz_tick", |b| {
            b.iter(|| {
                meta_seq = meta_seq.wrapping_add(1);
                let now = 2_000 + u64::from(meta_seq) * 33;
                for i in 1..=256u32 {
                    let entry = PresenceEntryRef {
                        header: PresenceEntryHeader {
                            peer_id: PeerId::new(u64::from(i)),
                            seq: meta_seq,
                            cursor_x_bits: (meta_seq as f32 + i as f32).to_bits(),
                            cursor_y_bits: (meta_seq as f32 * 0.5).to_bits(),
                            flags: PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META,
                            meta_len: MAX_PRESENCE_PAYLOAD_BYTES as u16,
                        },
                        meta: &full_meta,
                    };
                    let _ = meta_table
                        .ingest_update(SessionId::new(i), black_box(entry), now)
                        .expect("update 256x256");
                }
                let frames = meta_table
                    .flush_dirty_frames_into(black_box(room), now as u32, &mut meta_scratch)
                    .expect("flush 256x256");
                black_box(frames)
            });
        });
    }

    fn bench_sync_doc_and_room_fanout(c: &mut Criterion) {
        let mut doc = SyncDoc::new(PeerId::new(1));
        let k_lww = StateKey::of("bench.lww");
        let _ = doc.set_lww(k_lww, &0u64, 1_000).expect("seed lww");
        let mut dirty = Vec::with_capacity(16);
        doc.drain_dirty_slots(&mut dirty);

        let mut step = 1u64;
        c.bench_function("sync_doc_lww_write_and_read", |b| {
            b.iter(|| {
                step += 1;
                let _ = doc
                    .set_lww(black_box(k_lww), &black_box(step), 1_000 + step)
                    .expect("set lww");
                doc.drain_dirty_slots(&mut dirty);
                black_box(doc.read_lww_u64(black_box(k_lww)))
            });
        });

        let k_rga = StateKey::of("bench.rga1k");
        c.bench_function("sync_doc_rga_1k_insert_and_read", |b| {
            b.iter(|| {
                let mut d = SyncDoc::new(PeerId::new(1));
                for i in 0..1_000u32 {
                    let _ = d.rga_push(black_box(k_rga), &black_box(i)).expect("push");
                }
                black_box(
                    d.read_rga_visible_ids(black_box(k_rga))
                        .map_or(0, <[_]>::len),
                )
            });
        });

        // Build a 1,000-node multi-peer interleaved RGA list and benchmark full join snapshot
        // extraction (`delta_since`) + batched application (`apply_delta_with_frontier`).
        let mut server_rga = SyncDoc::new(PeerId::new(999));
        let mut peer_docs: Vec<SyncDoc> =
            (1..=4u64).map(|p| SyncDoc::new(PeerId::new(p))).collect();
        for step in 0..1_000u32 {
            let p_idx = (step as usize) % peer_docs.len();
            let anchor = server_rga
                .read_rga_visible_ids(k_rga)
                .and_then(|s| (!s.is_empty()).then(|| s[(step as usize * 7) % s.len()]));
            let (_, rec) = peer_docs[p_idx]
                .rga_insert_after(k_rga, anchor, &step)
                .expect("peer insert");
            let _ = server_rga
                .apply_record(&rec, 1_000 + u64::from(step))
                .expect("server apply");
        }
        let join_snapshot = server_rga.delta_since(&VersionVector::new());
        c.bench_function("rga_multi_peer_join_snapshot_1k", |b| {
            b.iter(|| {
                let mut joining = SyncDoc::new(PeerId::new(500));
                let applied = joining
                    .apply_delta_with_frontier(black_box(&join_snapshot), 5_000, true)
                    .expect("apply 1k snapshot");
                black_box((
                    applied,
                    joining.read_rga_visible_ids(k_rga).map_or(0, <[_]>::len),
                ))
            });
        });

        let room_id = RoomId::of("bench.room64");
        let mut room = Room::new(
            RoomConfig::new(room_id).with_max_peers(64),
            &ManualSyncRandom::new(1),
        )
        .expect("room");
        let mut drain_buf = Vec::with_capacity(16);
        for i in 1..=64u32 {
            let sid = SessionId::new(i).expect("sid");
            room.handle_sync_frame(
                sid,
                SyncFrame::new(
                    room_id,
                    SyncBody::JoinRoom {
                        last_seq: 0,
                        room_epoch: 0,
                        accept_less: false,
                        peer_id: PeerId::new(u64::from(i)),
                        role: PeerRole::CrdtPeer,
                        version_vector: VersionVector::new(),
                    },
                ),
                1_000,
            )
            .expect("join 64");
            let _ = room.drain_peer_outbound(sid, &mut drain_buf);
            drain_buf.clear();
        }

        let sender_sid = SessionId::new(1).expect("sender");
        let mut sender_doc = SyncDoc::new(PeerId::new(1));
        let mut fan_step = 0u64;
        c.bench_function("room_64_peer_delta_fanout", |b| {
            b.iter(|| {
                fan_step += 1;
                let now = 2_000 + fan_step;
                let rec = sender_doc
                    .set_lww(black_box(k_lww), &black_box(fan_step), now)
                    .expect("local lww");
                let delta = NvCrdtDelta::new(
                    PeerId::new(1),
                    sender_doc.version_vector().clone(),
                    vec![rec],
                );
                room.handle_sync_frame(
                    sender_sid,
                    SyncFrame::new(
                        room_id,
                        SyncBody::SyncDelta {
                            room_epoch: room.room_epoch(),
                            delta,
                        },
                    ),
                    now,
                )
                .expect("fanout");
                let mut total_pkts = 0usize;
                for i in 1..=64u32 {
                    drain_buf.clear();
                    total_pkts +=
                        room.drain_peer_outbound(SessionId::new(i).expect("sid"), &mut drain_buf);
                }
                black_box(total_pkts)
            });
        });
    }

    criterion_group!(
        benches,
        bench_presence_frames,
        bench_presence_table_256_tick,
        bench_sync_doc_and_room_fanout
    );
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native_bench::benches);
