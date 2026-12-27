//! Microbenchmarks comparing `NvWireProjection` vs `HtmlDsdProjection` incremental commit
//! latency & wire byte size on a 500-node collaborative board plus 64-peer `RoomRegistry`
//! zero-alloc presence ticks.

use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use nativeview_backend_web::WebBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_sync::{
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceOp, RoomConfig, RoomId, SessionId, SyncBody, SyncFrame, encode_single_presence_into,
};
use nativeview_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, MemoryRoomBroker, NvWireProjection, RoomBroker,
    RoomBrokerKind, RoomBrokerNotification, RoomBrokerPacketView, RoomRegistry,
    SyncPresenceTickScratch, UiProjection, with_encoded_room_packet,
};
use nativeview_tables::tables::TextContent;
use nativeview_web_html::{StreamBoundary, StreamSlotRole};

fn build_500_node_board() -> (NodeStore, NodeId, ChangeSet) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut target_text = NodeId::ROOT;

    let mut tx = store.tx();
    let mut top_children = Vec::with_capacity(20);

    // 10 output slots x 45 nodes = 450 nodes + 1 input slot x 40 nodes = ~500 nodes total.
    for slot_idx in 0..10usize {
        let slot = tx.create();
        tx.edit::<StreamBoundary>(slot)
            .stream_slot(&format!("slot-{slot_idx}"))
            .slot_role(Some(StreamSlotRole::Output));
        let mut slot_children = Vec::with_capacity(45);
        for item_idx in 0..45usize {
            let child = tx.create();
            tx.edit::<TextContent>(child)
                .text(&format!("Card {slot_idx}-{item_idx}: Collaborative item"));
            if slot_idx == 0 && item_idx == 0 {
                target_text = child;
            }
            slot_children.push(child);
        }
        tx.set_children(slot, &slot_children);
        top_children.push(slot);
    }

    let input_slot = tx.create();
    tx.edit::<StreamBoundary>(input_slot)
        .stream_slot("composer-input")
        .slot_role(Some(StreamSlotRole::Input));
    let mut input_children = Vec::with_capacity(39);
    for i in 0..39usize {
        let child = tx.create();
        tx.edit::<TextContent>(child)
            .text(&format!("Draft control {i}"));
        input_children.push(child);
    }
    tx.set_children(input_slot, &input_children);
    top_children.push(input_slot);

    tx.set_children(NodeId::ROOT, &top_children);
    tx.commit_into(&mut changes);
    (store, target_text, changes)
}

fn bench_projections_500_nodes(c: &mut Criterion) {
    let mut group = c.benchmark_group("projection_500_node_board");

    // 1. NvWireProjection incremental commit (1 mutated node out of 500).
    let (mut wire_store, wire_target, mut wire_changes) = build_500_node_board();
    let mut wire_proj = NvWireProjection::new();
    let init_wire = wire_proj.encode_full_slice(&wire_store).len();
    let mut flip = false;
    {
        let mut tx = wire_store.tx();
        tx.edit::<TextContent>(wire_target)
            .text("Card 0-0: Updated A");
        tx.commit_into(&mut wire_changes);
    }
    let delta_wire_bytes = wire_proj
        .encode_commit_slice(&wire_store, &wire_changes)
        .len();
    black_box((init_wire, delta_wire_bytes));

    group.bench_function(
        BenchmarkId::new("nv_wire_emit_commit", format!("{delta_wire_bytes}B")),
        |b| {
            b.iter(|| {
                flip = !flip;
                let label = if flip {
                    "Card 0-0: Updated A"
                } else {
                    "Card 0-0: Updated B"
                };
                {
                    let mut tx = wire_store.tx();
                    tx.edit::<TextContent>(wire_target).text(label);
                    tx.commit_into(&mut wire_changes);
                }
                let out = wire_proj
                    .emit_commit(&wire_store, &wire_changes)
                    .expect("emit_commit");
                black_box(out.map_or(0, |o| o.as_bytes().len()))
            });
        },
    );

    group.bench_function(
        BenchmarkId::new(
            "nv_wire_encode_commit_slice",
            format!("{delta_wire_bytes}B"),
        ),
        |b| {
            b.iter(|| {
                flip = !flip;
                let label = if flip {
                    "Card 0-0: Updated A"
                } else {
                    "Card 0-0: Updated B"
                };
                {
                    let mut tx = wire_store.tx();
                    tx.edit::<TextContent>(wire_target).text(label);
                    tx.commit_into(&mut wire_changes);
                }
                let slice = wire_proj.encode_commit_slice(&wire_store, &wire_changes);
                black_box(slice.len())
            });
        },
    );

    // 2. HtmlDsdProjection incremental commit (1 mutated node inside slot-0 out of 500 nodes).
    let (mut dsd_store, dsd_target, mut dsd_changes) = build_500_node_board();
    let mut dsd_proj = HtmlDsdProjection::new(
        WebBackend::new(),
        HtmlDsdConfig::default().with_max_live_updates(usize::MAX),
    );
    let init_dsd = dsd_proj
        .emit_initial(&dsd_store)
        .expect("emit_initial")
        .map_or(0, |o| o.as_bytes().len());
    {
        let mut tx = dsd_store.tx();
        tx.edit::<TextContent>(dsd_target)
            .text("Card 0-0: Updated A");
        tx.commit_into(&mut dsd_changes);
    }
    let delta_dsd_bytes = dsd_proj
        .emit_commit(&dsd_store, &dsd_changes)
        .expect("emit_commit")
        .map_or(0, |o| o.as_bytes().len());
    black_box((init_dsd, delta_dsd_bytes));

    let mut dsd_flip = false;
    group.bench_function(
        BenchmarkId::new(
            "html_dsd_incremental_slot_delta",
            format!("{delta_dsd_bytes}B"),
        ),
        |b| {
            b.iter(|| {
                dsd_flip = !dsd_flip;
                let label = if dsd_flip {
                    "Card 0-0: Updated A"
                } else {
                    "Card 0-0: Updated B"
                };
                {
                    let mut tx = dsd_store.tx();
                    tx.edit::<TextContent>(dsd_target).text(label);
                    tx.commit_into(&mut dsd_changes);
                }
                let out = dsd_proj
                    .emit_commit(&dsd_store, &dsd_changes)
                    .expect("emit_commit");
                black_box(out.map_or(0, |o| o.as_bytes().len()))
            });
        },
    );

    // 3. HtmlDsdProjection clean-frame scan (0 dirty nodes).
    let clean_changes = ChangeSet::default();
    group.bench_function("html_dsd_clean_frame_noop", |b| {
        b.iter(|| {
            let out = dsd_proj
                .emit_commit(black_box(&dsd_store), black_box(&clean_changes))
                .expect("clean commit");
            black_box(out.is_none())
        });
    });

    group.finish();
}

fn bench_presence_tick_64_peers(c: &mut Criterion) {
    let room_id = RoomId::of("bench-presence-64");
    let registry = RoomRegistry::new();
    registry
        .create_default_room(RoomConfig::new(room_id).with_max_peers(128))
        .expect("create room");

    let mut outbound = Vec::with_capacity(256);
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let peer_count = 64usize;
    for i in 1..=peer_count {
        let sid = SessionId::new(i as u32).expect("nonzero sid");
        let pid = PeerId::new(i as u64);
        let join = SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: pid,
                role: PeerRole::CrdtPeer,
                version_vector: Default::default(),
            },
        )
        .encode_bytes()
        .expect("encode join");
        outbound.clear();
        registry
            .handle_sync_frame_bytes(sid, &join, 1_000, &mut outbound)
            .expect("join");
    }

    let mut scratch = SyncPresenceTickScratch::with_capacity(peer_count);
    let mut seq = 1u32;
    let mut ts = 2_000u64;

    c.bench_function("room_registry_presence_tick_64_peers", |b| {
        b.iter(|| {
            seq = seq.wrapping_add(1).max(1);
            ts += 33;
            for i in 1..=peer_count {
                let sid = SessionId::new(i as u32).expect("nonzero sid");
                let pid = PeerId::new(i as u64);
                let entry = PresenceEntryRef {
                    header: PresenceEntryHeader {
                        peer_id: pid,
                        seq,
                        cursor_x_bits: (i as f32 + seq as f32).to_bits(),
                        cursor_y_bits: (i as f32 * 1.5).to_bits(),
                        flags: 0,
                        meta_len: 0,
                    },
                    meta: &[],
                };
                let len = encode_single_presence_into(
                    room_id,
                    PresenceOp::Update,
                    ts as u32,
                    entry,
                    &mut stack,
                )
                .expect("encode");
                outbound.clear();
                registry
                    .handle_presence_bytes(sid, &stack[..len], ts, &mut outbound)
                    .expect("ingest");
            }
            let mut bytes = 0usize;
            let (frames, _) = registry
                .tick_presence_into(ts, &mut scratch, |_rid, _sids, raw| {
                    bytes += raw.len();
                })
                .expect("tick");
            black_box((frames, bytes))
        });
    });
}

fn bench_nvsb_codec_and_memory_broker_fanout(c: &mut Criterion) {
    let mut group = c.benchmark_group("room_broker");
    let room_id = RoomId::of("bench-nvsb-room");
    let payload_64 = [0x42u8; 64];
    let payload_256 = [0x42u8; 256];

    group.bench_function("nvsb_encode_decode_64b", |b| {
        b.iter(|| {
            let n = with_encoded_room_packet(
                RoomBrokerKind::PresenceUpdate,
                1,
                room_id,
                black_box(&payload_64),
                |wire| {
                    let view = RoomBrokerPacketView::decode(wire).expect("decode");
                    black_box(view.payload.len())
                },
            )
            .expect("encode");
            black_box(n)
        });
    });

    group.bench_function("nvsb_encode_decode_256b", |b| {
        b.iter(|| {
            let n = with_encoded_room_packet(
                RoomBrokerKind::CrdtDelta,
                1,
                room_id,
                black_box(&payload_256),
                |wire| {
                    let view = RoomBrokerPacketView::decode(wire).expect("decode");
                    black_box(view.payload.len())
                },
            )
            .expect("encode");
            black_box(n)
        });
    });

    let broker = Arc::new(MemoryRoomBroker::new());
    let sink = Arc::new(AtomicUsize::new(0));
    let s1 = Arc::clone(&sink);
    let _sub1 = broker.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.origin_node_id != 1
        {
            s1.fetch_add(view.payload.len(), Ordering::Relaxed);
        }
    }));
    let s2 = Arc::clone(&sink);
    let _sub2 = broker.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.origin_node_id != 2
        {
            s2.fetch_add(view.payload.len(), Ordering::Relaxed);
        }
    }));

    group.bench_function("memory_room_broker_2node_fanout_64b", |b| {
        b.iter(|| {
            with_encoded_room_packet(
                RoomBrokerKind::PresenceUpdate,
                1,
                room_id,
                black_box(&payload_64),
                |wire| {
                    broker.publish_packet(wire);
                },
            )
            .expect("publish");
            black_box(sink.load(Ordering::Relaxed))
        });
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_projections_500_nodes,
    bench_presence_tick_64_peers,
    bench_nvsb_codec_and_memory_broker_fanout
);
criterion_main!(benches);
