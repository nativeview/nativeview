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
