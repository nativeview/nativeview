//! Criterion micro-benchmarks for `nativeview-wire-core`: `NvWireFrame` v2 XXH64 framing roundtrip,
//! handshake decoding, and certificate hash parsing.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_wire_core::{
        parse_cert_hash_hex, NvWireClientSession, NvWireFrame, NvWireFrameRef, NvWireHelloAck,
        NvWireKind, WireSessionId, DEFAULT_MAX_WIRE_FRAME_BYTES,
    };

    fn bench_wire_core(c: &mut Criterion) {
        let delta_bytes = vec![0x5Au8; 512];
        let frame = NvWireFrame::new(NvWireKind::CommandDelta, 42, delta_bytes);
        let wire_bytes = frame.encode().expect("valid bench wire frame");
        let mut scratch = Vec::with_capacity(wire_bytes.len());
        let ack = NvWireHelloAck {
            session_id: WireSessionId(77),
            schema_version: 2,
            server_capabilities: 0x35,
        };
        let ack_bytes = ack.encode();
        let cert_hex = "ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67:89";

        c.bench_function("wire_core_hello_ack_roundtrip", |b| {
            b.iter(|| {
                let decoded = NvWireHelloAck::decode(black_box(&ack_bytes))
                    .expect("valid bench ack decode");
                black_box(decoded.session_id)
            });
        });

        c.bench_function("wire_core_parse_cert_hash_hex", |b| {
            b.iter(|| {
                let hash = parse_cert_hash_hex(black_box(cert_hex)).expect("valid cert hash");
                black_box(hash[0])
            });
        });

        c.bench_function("wire_core_frame_xxh64_encode_decode", |b| {
            b.iter(|| {
                black_box(&frame)
                    .encode_into(&mut scratch)
                    .expect("valid bench frame encode");
                let decoded =
                    NvWireFrameRef::decode(&scratch, DEFAULT_MAX_WIRE_FRAME_BYTES)
                        .expect("valid bench frame decode");
                black_box(decoded.payload.len())
            });
        });

        let ping_wire = NvWireFrame::new(NvWireKind::Ping, 1, vec![0x42u8; 64])
            .encode()
            .expect("valid ping");
        let mut session = NvWireClientSession::new("bench-token", "bench-client");
        c.bench_function("wire_core_session_ping_pong_64b", |b| {
            b.iter(|| {
                let ev = session
                    .ingest_frame_ref(black_box(&ping_wire))
                    .expect("valid ping ingest");
                let pong = session.pop_outbound().expect("pong queued");
                black_box((ev, pong.len()))
            });
        });

        c.bench_function("wire_core_session_ping_pong_64b_recycled", |b| {
            b.iter(|| {
                let ev = session
                    .ingest_frame_ref(black_box(&ping_wire))
                    .expect("valid ping ingest");
                let mut len = 0usize;
                session.drain_outbound(|wire| len = wire.len());
                black_box((ev, len))
            });
        });

        let event_ring = vec![0x33u8; 1024];
        c.bench_function("wire_core_session_encode_event_batch_1kb", |b| {
            b.iter(|| {
                let wire = session
                    .encode_event_batch(black_box(&event_ring))
                    .expect("valid event batch");
                black_box(wire.len())
            });
        });
    }

    criterion_group!(benches, bench_wire_core);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
