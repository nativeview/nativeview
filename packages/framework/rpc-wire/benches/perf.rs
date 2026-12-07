//! Criterion latency benchmarks for `nativeview-rpc-wire`:
//! - Binary `codec` encode/decode hot paths (`RpcOp::{Call, Reply}`, `PushOp::Invalidate`)
//! - `TagInvalidationHub::collect_targets_into` fan-out across 64 subscribed peers
//! - Live loopback QUIC (`nv-wire-2` dedicated stream 1) and WSS CBOR RPC round-trips

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_rpc::{call, procedures, ProcId, ReplyKind, Tag64};
use nativeview_rpc_wire::{
    encode_push_invalidate_into, encode_rpc_call_into, encode_rpc_reply_into,
    frame_rpc_payload_into, PushInvalidateView, RpcMessageView, RpcReplyView, TagInvalidationHub,
    TagInvalidationHubConfig, WireRpcServer, WireRpcServerConfig, WireTransport,
    WireTransportConfig,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nativeview_wire::{
    generate_bearer_token, NvWireClient, NvWireClientConfig, NvWireServer, NvWireServerConfig,
};

procedures! {
    query WirePing = "bench.v1.WireRpc/Ping" (u64) -> u64, ();
}

fn bench_wire_codec_and_hub(c: &mut Criterion) {
    let proc_id = ProcId::of("issues.v1.Issues/List");
    let headers: [(&str, &[u8]); 2] = [
        ("authorization", b"Bearer tok_benchmark_token"),
        ("x-req-id", b"req-0001"),
    ];
    let body = vec![0xABu8; 256];
    let tags: Vec<Tag64> = (0..8u64).map(|i| Tag64::keyed("issue", i)).collect();

    let mut payload = Vec::with_capacity(512);
    let mut framed = Vec::with_capacity(512);

    c.bench_function("nv_rpc_wire_codec_call_encode_frame_decode_256b", |b| {
        b.iter(|| {
            encode_rpc_call_into(
                black_box(42),
                proc_id,
                &headers,
                black_box(&body),
                &mut payload,
            )
            .expect("encode call");
            frame_rpc_payload_into(1, &payload, &mut framed).expect("frame call");
            let _ = black_box(&framed);
            let msg = RpcMessageView::decode(black_box(&payload), 4096).expect("decode call");
            let _ = black_box(msg);
        });
    });

    c.bench_function("nv_rpc_wire_codec_reply_8tags_encode_decode_256b", |b| {
        b.iter(|| {
            encode_rpc_reply_into(
                black_box(42),
                200,
                ReplyKind::Ok,
                black_box(&tags),
                false,
                black_box(&body),
                &mut payload,
            )
            .expect("encode reply");
            let view = RpcReplyView::decode(black_box(&payload), 4096).expect("decode reply");
            let mut sum = 0u64;
            for t in view.tags() {
                sum = sum.wrapping_add(t.raw());
            }
            black_box(sum)
        });
    });

    encode_push_invalidate_into(7, 100, false, &tags, &mut payload).expect("encode inv");
    c.bench_function("nv_rpc_wire_codec_push_invalidate_8tags_decode", |b| {
        b.iter(|| {
            let view = PushInvalidateView::decode(black_box(&payload)).expect("decode inv");
            let mut sum = 0u64;
            for t in view.tags() {
                sum = sum.wrapping_add(t.raw());
            }
            black_box(sum)
        });
    });

    let hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let shared = Tag64::of("issues.list");
    for sid in 1..=64u32 {
        hub.on_peer_connected(sid, format!("tok-{sid}"));
        hub.subscribe(sid, [shared, Tag64::keyed("peer", u64::from(sid))]);
    }
    let mut out = Vec::with_capacity(128);
    c.bench_function("nv_rpc_wire_hub_collect_targets_64_peers", |b| {
        b.iter(|| {
            hub.collect_targets_into(black_box(&[shared]), false, Some(1), &mut out);
            black_box(out.len())
        });
    });

    // Multi-tag high-peer fan-out stress bench (8 overlapping tags across 256 peers, O(k log k)
    // zero-alloc sort_unstable + dedup).
    let stress_hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let shared_8: [Tag64; 8] = core::array::from_fn(|i| Tag64::keyed("stress.tag", i as u64));
    for sid in 1..=256u32 {
        stress_hub.on_peer_connected(sid, format!("tok-{sid}"));
        let sub_tags = [
            shared_8[(sid as usize) % 8],
            shared_8[((sid as usize) + 1) % 8],
            shared_8[((sid as usize) + 3) % 8],
            Tag64::keyed("peer", u64::from(sid)),
        ];
        stress_hub.subscribe(sid, sub_tags);
    }
    let mut stress_out = Vec::with_capacity(1024);
    c.bench_function("nv_rpc_wire_hub_collect_targets_8tags_256_peers", |b| {
        b.iter(|| {
            stress_hub.collect_targets_into(black_box(&shared_8), false, Some(1), &mut stress_out);
            black_box(stress_out.len())
        });
    });
}

fn bench_live_loopback_transports(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("build tokio runtime");

    let (wire_server, _wire_rpc, quic_transport, wss_transport) = rt.block_on(async {
        let mut reg = RpcRegistry::<(), ()>::builder();
        reg.register::<WirePing, _, _>(|_cx: Cx<(), ()>, n: u64| async move {
            Ok(n.wrapping_add(1))
        });
        let rpc_server = Server::new(
            (),
            reg.build(),
            AnonymousAuth,
            CsrfPolicy::allow_origins(["http://127.0.0.1"]),
            ServerConfig::default(),
        );
        let token = generate_bearer_token();
        let wire_server = NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("addr"),
            "127.0.0.1:0".parse().expect("addr"),
            token.clone(),
        ))
        .await
        .expect("bind wire server");
        let wire_rpc = WireRpcServer::attach(
            &wire_server,
            rpc_server,
            WireRpcServerConfig::default(),
        )
        .expect("attach wire rpc server");

        let client_cfg = NvWireClientConfig::new(token, "bench-client")
            .with_cert_sha256(wire_server.cert_sha256());
        let quic_client = NvWireClient::connect_quic(wire_server.quic_addr(), &client_cfg)
            .await
            .expect("connect quic");
        let quic_transport =
            WireTransport::from_owned_wire_client(quic_client, WireTransportConfig::default())
                .expect("quic transport");

        let wss_url = format!("wss://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port());
        let wss_client = NvWireClient::connect_ws(&wss_url, &client_cfg)
            .await
            .expect("connect wss");
        let wss_transport =
            WireTransport::from_owned_wire_client(wss_client, WireTransportConfig::default())
                .expect("wss transport");

        (wire_server, wire_rpc, quic_transport, wss_transport)
    });

    c.bench_function("nv_rpc_wire_live_quic_stream1_cbor_rpc", |b| {
        b.iter(|| {
            let reply = rt
                .block_on(call::<WirePing>(&quic_transport, black_box(&41u64)))
                .expect("quic rpc");
            black_box(reply.value)
        });
    });

    c.bench_function("nv_rpc_wire_live_wss_cbor_rpc", |b| {
        b.iter(|| {
            let reply = rt
                .block_on(call::<WirePing>(&wss_transport, black_box(&41u64)))
                .expect("wss rpc");
            black_box(reply.value)
        });
    });

    c.bench_function("nv_rpc_wire_broker_nvib_encode_decode_8tags", |b| {
        use nativeview_rpc_wire::{with_encoded_broker_event, BrokerEventView};
        let tags: [Tag64; 8] = core::array::from_fn(|i| Tag64::keyed("broker.tag", i as u64));
        b.iter(|| {
            with_encoded_broker_event(black_box(42), black_box(7), false, black_box(&tags), |pkt| {
                let view = BrokerEventView::decode(pkt).expect("decode nvib");
                black_box(view.tag_count())
            })
            .expect("encode nvib")
        });
    });

    c.bench_function("nv_rpc_wire_broker_memory_2hub_fanout", |b| {
        use std::sync::Arc;
        use nativeview_rpc_wire::{
            InvalidationBroker, MemoryInvalidationBroker, TagInvalidationHub,
            TagInvalidationHubConfig,
        };
        let broker = Arc::new(MemoryInvalidationBroker::new());
        let hub_a = TagInvalidationHub::new(TagInvalidationHubConfig::default());
        let hub_b = TagInvalidationHub::new(TagInvalidationHubConfig::default());
        let tags: [Tag64; 4] = core::array::from_fn(|i| Tag64::keyed("cluster.shard", i as u64));
        for hub in [&hub_a, &hub_b] {
            for sid in 1..=64u32 {
                hub.on_peer_connected(sid, format!("tok-{sid}"));
                hub.subscribe(sid, [tags[(sid as usize) % 4]]);
            }
        }
        let _ga = hub_a.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
        let _gb = hub_b.attach_broker(Arc::clone(&broker) as Arc<dyn InvalidationBroker>);
        b.iter(|| black_box(hub_a.publish(black_box(&tags), false, None).seq));
    });

    drop(quic_transport);
    drop(wss_transport);
    wire_server.shutdown();
}

criterion_group!(
    benches,
    bench_wire_codec_and_hub,
    bench_live_loopback_transports
);
criterion_main!(benches);
