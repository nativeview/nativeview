//! Zero-allocation heap-guard suite for `nativeview-wire` hot paths.

use std::hint::black_box;
use std::sync::Mutex;

#[cfg(feature = "client")]
use nativeview_wire::{is_valid_pair_host, WireResyncState};
use nativeview_wire::{
    verify_bearer_token, NvWireFrame, NvWireFrameRef, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn counting_alloc_positive_probe() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (nonzero, allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    drop(nonzero);
    assert!(
        allocs >= 1,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {allocs})"
    );
}

#[test]
fn bearer_token_verification_is_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let expected = "nv-secret-token-0123456789abcdef0123456789abcdef";
    let wrong_same_len = "nv-secret-token-0123456789abcdef0123456789abcde0";
    let wrong_short = "nv-secret-token";

    let (results, allocs) = count_allocs(|| {
        let a = verify_bearer_token(black_box(expected), black_box(expected));
        let b = verify_bearer_token(black_box(expected), black_box(wrong_same_len));
        let c = verify_bearer_token(black_box(expected), black_box(wrong_short));
        let d = verify_bearer_token(black_box(""), black_box(""));
        (a, b, c, d)
    });

    assert_eq!(results, (true, false, false, false));
    assert_eq!(
        allocs, 0,
        "verify_bearer_token hot path must allocate 0 bytes (got {allocs})"
    );
}

#[cfg(feature = "client")]
#[test]
fn pair_host_validation_and_resync_state_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (ok, allocs) = count_allocs(|| {
        let valid_dns = is_valid_pair_host(black_box("dev-host.local"));
        let valid_v4 = is_valid_pair_host(black_box("127.0.0.1"));
        let valid_v6 = is_valid_pair_host(black_box("[::1]"));
        let bad_space = is_valid_pair_host(black_box("bad host"));
        let bad_dot = is_valid_pair_host(black_box(".leading-dot"));
        let bad_v6 = is_valid_pair_host(black_box("[not-ipv6]"));

        let mut resync = WireResyncState::new();
        let mut sends = 0u32;
        resync.on_session_started(1, false, false);
        assert!(resync.should_apply(false, false));

        // Failed send must allow a retry; successful send deduplicates within epoch.
        resync.on_overflowed(1, || false);
        assert!(resync.is_waiting_for_keyframe());
        assert!(!resync.should_apply(false, false));
        assert!(resync.should_apply(true, false));

        resync.on_decode_error(1, || {
            sends += 1;
            true
        });
        resync.on_decode_error(1, || {
            sends += 1;
            true
        });
        resync.mark_keyframe_applied();
        assert!(!resync.is_waiting_for_keyframe());

        resync.on_session_started(2, true, true);
        assert!(resync.is_waiting_for_keyframe());
        resync.mark_keyframe_applied();

        valid_dns && valid_v4 && valid_v6 && !bad_space && !bad_dot && !bad_v6 && sends == 1
    });

    assert!(ok);
    assert_eq!(
        allocs, 0,
        "is_valid_pair_host and WireResyncState hot paths must allocate 0 bytes (got {allocs})"
    );
}

#[test]
fn wire_frame_xxh64_roundtrip_into_reused_buffer_is_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let frame = NvWireFrame::new(NvWireKind::CommandDelta, 42, vec![0xA5u8; 1024]);
    let mut buf = Vec::with_capacity(2048);

    // Warm up capacity once.
    frame.encode_into(&mut buf).expect("warmup encode");

    let (payload_len, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..16 {
            black_box(&frame)
                .encode_into(&mut buf)
                .expect("zero-alloc encode_into");
            let decoded = NvWireFrameRef::decode(&buf, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .expect("zero-alloc decode");
            total += decoded.payload.len();
        }
        black_box(total)
    });

    assert_eq!(payload_len, 16 * 1024);
    assert_eq!(
        allocs, 0,
        "NvWireFrame::encode_into + NvWireFrameRef::decode hot path must allocate 0 bytes (got {allocs})"
    );
}

#[cfg(feature = "server")]
#[test]
fn server_broadcast_encodes_without_intermediate_vec_or_frame_clone() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let server = nativeview_wire::NvWireServer::bind_sync(nativeview_wire::NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("valid addr"),
        "127.0.0.1:0".parse().expect("valid addr"),
        "zero-alloc-token",
    ))
    .expect("bind server");

    let kf_payload = vec![0x5Au8; 4096];
    let delta_payload = vec![0xA5u8; 1024];
    let dgram = NvWireFrame::new(NvWireKind::Presence, 7, vec![0x77u8; 128]).with_xxh64(false);

    // Warm up server locks once.
    assert_eq!(server.broadcast_scene_keyframe(1, &kf_payload).unwrap(), 0);

    // 1. broadcast_scene_keyframe encodes directly from &[u8] into one Bytes buffer (1 alloc, down from 2).
    let (kf_sent, kf_allocs) = count_allocs(|| {
        server
            .broadcast_scene_keyframe(2, black_box(&kf_payload))
            .expect("broadcast keyframe")
    });
    assert_eq!(kf_sent, 0);
    assert_eq!(
        kf_allocs, 1,
        "broadcast_scene_keyframe must perform strictly 1 heap alloc for the wire Bytes (got {kf_allocs})"
    );

    // 2. broadcast_command_delta with 0 peers validates header and clears latest_keyframe with 0 allocs;
    // encoding directly via encode_wire_frame_parts performs strictly 1 alloc (down from 2).
    let (delta_sent, delta_zero_peer_allocs) = count_allocs(|| {
        server
            .broadcast_command_delta(3, black_box(&delta_payload))
            .expect("broadcast delta")
    });
    assert_eq!(delta_sent, 0);
    assert_eq!(
        delta_zero_peer_allocs, 0,
        "broadcast_command_delta with 0 peers must perform 0 heap allocs (got {delta_zero_peer_allocs})"
    );

    let (encoded_delta_len, delta_encode_allocs) = count_allocs(|| {
        nativeview_wire::framing::encode_wire_frame_parts(
            nativeview_wire::NvWireChannel::UiScene,
            NvWireKind::CommandDelta,
            nativeview_wire::NV_WIRE_FLAG_XXH64,
            4,
            black_box(&delta_payload),
        )
        .expect("encode delta")
        .len()
    });
    assert_eq!(encoded_delta_len, delta_payload.len() + 16 + 8);
    assert_eq!(
        delta_encode_allocs, 1,
        "encode_wire_frame_parts must perform strictly 1 heap alloc (got {delta_encode_allocs})"
    );

    // 3. broadcast_datagram with 0 peers performs 0 allocs (no frame.clone()), and encoding with
    // NV_WIRE_FLAG_DATAGRAM performs strictly 1 alloc (down from 2).
    let (dgram_sent, dgram_zero_peer_allocs) = count_allocs(|| {
        server
            .broadcast_datagram(black_box(&dgram))
            .expect("broadcast datagram")
    });
    assert_eq!(dgram_sent, 0);
    assert_eq!(
        dgram_zero_peer_allocs, 0,
        "broadcast_datagram with 0 peers must perform 0 heap allocs (got {dgram_zero_peer_allocs})"
    );

    let (encoded_dgram_len, dgram_encode_allocs) = count_allocs(|| {
        let mut hdr = dgram.header().expect("header");
        hdr.flags |= nativeview_wire::NV_WIRE_FLAG_DATAGRAM;
        nativeview_wire::framing::encode_wire_frame_bytes(hdr, black_box(&dgram.payload))
            .expect("encode datagram")
            .len()
    });
    assert_eq!(encoded_dgram_len, dgram.payload.len() + 16);
    assert_eq!(
        dgram_encode_allocs, 1,
        "datagram encode_wire_frame_bytes must perform strictly 1 heap alloc (got {dgram_encode_allocs})"
    );

    // 4. send_scene_keyframe_to_peer to unknown peer performs 0 allocs.
    let (sent_unknown, unknown_peer_allocs) = count_allocs(|| {
        server
            .send_scene_keyframe_to_peer(999, 5, black_box(&kf_payload))
            .expect("send unknown")
    });
    assert!(!sent_unknown);
    assert_eq!(
        unknown_peer_allocs, 0,
        "send_scene_keyframe_to_peer for absent peer must perform 0 heap allocs (got {unknown_peer_allocs})"
    );
}

#[test]
fn read_stream_frame_is_zero_alloc_for_empty_frames_and_single_alloc_for_payloads() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("current_thread runtime");

    let empty_wire = NvWireFrame::new(NvWireKind::Ping, 7, Vec::new())
        .encode()
        .expect("encode ping");
    let payload_wire = NvWireFrame::new(NvWireKind::SceneKeyframe, 9, vec![0xABu8; 4096])
        .encode()
        .expect("encode keyframe");

    // Warm runtime task machinery once.
    let _ = rt.block_on(async {
        let mut cursor = std::io::Cursor::new(empty_wire.as_slice());
        nativeview_wire::framing::read_stream_frame(&mut cursor, DEFAULT_MAX_WIRE_FRAME_BYTES).await
    });

    // 1. Empty control frame: 0 heap allocations.
    let (ping, empty_allocs) = count_allocs(|| {
        rt.block_on(async {
            let mut cursor = std::io::Cursor::new(black_box(empty_wire.as_slice()));
            nativeview_wire::framing::read_stream_frame(&mut cursor, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .await
                .expect("read ping")
                .expect("some ping")
        })
    });
    assert_eq!(ping.kind, NvWireKind::Ping);
    assert!(ping.payload.is_empty());
    assert_eq!(
        empty_allocs, 0,
        "read_stream_frame for empty control frame must allocate 0 bytes (got {empty_allocs})"
    );

    // 2. Non-empty 4 KiB payload frame: strictly 1 heap allocation (down from 2).
    let (kf, payload_allocs) = count_allocs(|| {
        rt.block_on(async {
            let mut cursor = std::io::Cursor::new(black_box(payload_wire.as_slice()));
            nativeview_wire::framing::read_stream_frame(&mut cursor, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .await
                .expect("read keyframe")
                .expect("some keyframe")
        })
    });
    assert_eq!(kf.kind, NvWireKind::SceneKeyframe);
    assert_eq!(kf.payload.len(), 4096);
    assert!(kf.payload.iter().all(|&b| b == 0xAB));
    assert_eq!(
        payload_allocs, 1,
        "read_stream_frame for non-empty payload must perform strictly 1 heap alloc (got {payload_allocs})"
    );
}
