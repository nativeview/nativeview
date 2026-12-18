//! Criterion micro-benchmarks for `nativeview-wire`: constant-time Bearer token auth and `NvWireFrame`
//! v2 XXH64 framing roundtrip.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_wire::{
        generate_bearer_token, verify_bearer_token, NvWireFrame, NvWireFrameRef, NvWireKind,
        NvWireServer, NvWireServerConfig, DEFAULT_MAX_WIRE_FRAME_BYTES,
    };

    fn bench_wire_auth_and_framing(c: &mut Criterion) {
        let token = generate_bearer_token();
        let wrong = generate_bearer_token();
        let frame = NvWireFrame::new(NvWireKind::CommandDelta, 7, vec![0xABu8; 1024]);
        let mut buf = Vec::with_capacity(1088);

        c.bench_function("wire_verify_bearer_token_match", |b| {
            b.iter(|| black_box(verify_bearer_token(black_box(&token), black_box(&token))));
        });

        c.bench_function("wire_verify_bearer_token_mismatch", |b| {
            b.iter(|| black_box(verify_bearer_token(black_box(&token), black_box(&wrong))));
        });

        c.bench_function("wire_frame_1kb_xxh64_roundtrip", |b| {
            b.iter(|| {
                black_box(&frame)
                    .encode_into(&mut buf)
                    .expect("valid wire frame encode");
                let decoded = NvWireFrameRef::decode(&buf, DEFAULT_MAX_WIRE_FRAME_BYTES)
                    .expect("valid wire frame decode");
                black_box(decoded.payload.len())
            });
        });

        let server = NvWireServer::bind_sync(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("valid addr"),
            "127.0.0.1:0".parse().expect("valid addr"),
            "bench-token",
        ))
        .expect("bind bench wire server");
        let keyframe_64kb = vec![0x5Au8; 64 * 1024];
        let delta_16kb = vec![0xA5u8; 16 * 1024];
        let dgram_frame = NvWireFrame::new(NvWireKind::Presence, 1, vec![0x77u8; 256])
            .with_xxh64(false);
        let mut seq = 1u32;

        c.bench_function("wire_server_broadcast_scene_keyframe_64kb", |b| {
            b.iter(|| {
                seq = seq.wrapping_add(1).max(1);
                let n = server
                    .broadcast_scene_keyframe(seq, black_box(&keyframe_64kb))
                    .expect("broadcast keyframe");
                black_box(n)
            });
        });

        c.bench_function("wire_server_broadcast_command_delta_16kb", |b| {
            b.iter(|| {
                seq = seq.wrapping_add(1).max(1);
                let n = server
                    .broadcast_command_delta(seq, black_box(&delta_16kb))
                    .expect("broadcast delta");
                black_box(n)
            });
        });

        c.bench_function("wire_server_broadcast_datagram_256b", |b| {
            b.iter(|| {
                let n = server
                    .broadcast_datagram(black_box(&dgram_frame))
                    .expect("broadcast datagram");
                black_box(n)
            });
        });
    }

    criterion_group!(benches, bench_wire_auth_and_framing);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
