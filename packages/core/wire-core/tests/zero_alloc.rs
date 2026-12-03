//! Zero-allocation heap-guard suite for `nve-wire-core` hot paths.

use std::hint::black_box;
use std::sync::Mutex;

use nve_wire_core::{
    constant_time_eq, format_cert_hash_hex, parse_cert_hash_hex, NveWireChannel, NveWireError,
    NveWireFrame, NveWireFrameRef, NveWireHeader, NveWireHelloAck, NveWireKind,
    DEFAULT_MAX_WIRE_FRAME_BYTES, NVE_WIRE_FLAG_XXH64, NVE_WIRE_HEADER_SIZE,
};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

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

    let (zeroed, zeroed_allocs) = count_allocs(|| black_box(vec![0u8; 64]));
    drop(zeroed);
    assert!(
        zeroed_allocs >= 1,
        "positive probe failed: zeroed Vec allocation must increment CountingAlloc (got {zeroed_allocs})"
    );
}

#[test]
fn wire_header_and_frame_encode_decode_are_zero_alloc_in_steady_state() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let header = NveWireHeader {
        channel: NveWireChannel::UiScene,
        kind: NveWireKind::CommandDelta,
        flags: NVE_WIRE_FLAG_XXH64,
        sequence: 99,
        payload_len: 128,
    };
    let frame_checked = NveWireFrame::new(NveWireKind::CommandDelta, 42, vec![0x5Au8; 128]);
    let frame_unchecked =
        NveWireFrame::new(NveWireKind::Presence, 43, vec![0xA5u8; 64]).with_xxh64(false);

    let mut scratch = Vec::with_capacity(256);
    frame_checked.encode_into(&mut scratch).unwrap();
    let mut corrupted = scratch.clone();
    corrupted[NVE_WIRE_HEADER_SIZE + 5] ^= 0x01;

    let ((hdr_rt, dec_checked_len, dec_unchecked_len, bad_ck), allocs) = count_allocs(|| {
        let raw_hdr = black_box(&header).to_bytes();
        let hdr_rt = NveWireHeader::decode(black_box(&raw_hdr), DEFAULT_MAX_WIRE_FRAME_BYTES)
            .expect("valid header");

        black_box(&frame_checked)
            .encode_into(&mut scratch)
            .expect("encode_into checked");
        let dec_checked = NveWireFrameRef::decode(black_box(&scratch), DEFAULT_MAX_WIRE_FRAME_BYTES)
            .expect("decode checked");
        let dec_checked_len = dec_checked.payload.len();

        black_box(&frame_unchecked)
            .encode_into(&mut scratch)
            .expect("encode_into unchecked");
        let dec_unchecked =
            NveWireFrameRef::decode(black_box(&scratch), DEFAULT_MAX_WIRE_FRAME_BYTES)
                .expect("decode unchecked");
        let dec_unchecked_len = dec_unchecked.payload.len();

        let bad_ck = matches!(
            NveWireFrameRef::decode(black_box(&corrupted), DEFAULT_MAX_WIRE_FRAME_BYTES),
            Err(NveWireError::ChecksumMismatch { .. })
        );

        (hdr_rt, dec_checked_len, dec_unchecked_len, bad_ck)
    });

    assert_eq!(
        allocs, 0,
        "NveWireHeader / NveWireFrame::encode_into / NveWireFrameRef::decode must perform 0 heap allocs, did {allocs}"
    );
    assert_eq!(hdr_rt, header);
    assert_eq!(dec_checked_len, 128);
    assert_eq!(dec_unchecked_len, 64);
    assert!(bad_ck);
}

#[test]
fn cert_hash_parse_constant_time_eq_and_handshake_views_are_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let expected_hash = [0xABu8; 32];
    let plain_hex = format_cert_hash_hex(&expected_hash);
    let colon_hex =
        "AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB";
    let ack = NveWireHelloAck {
        session_id: 77,
        schema_version: 2,
        server_capabilities: 0x0F,
    };
    let ((h1, h2, bad_len, eq_ok, eq_neq, eq_len, ack_rt), allocs) = count_allocs(|| {
        let h1 = parse_cert_hash_hex(black_box(&plain_hex)).expect("plain hex");
        let h2 = parse_cert_hash_hex(black_box(colon_hex)).expect("colon hex");
        let bad_len = parse_cert_hash_hex(black_box("abcd")).is_err();

        let eq_ok = constant_time_eq(black_box(b"nve_secret_token_123"), black_box(b"nve_secret_token_123"));
        let eq_neq = constant_time_eq(black_box(b"nve_secret_token_123"), black_box(b"nve_secret_token_124"));
        let eq_len = constant_time_eq(black_box(b"short"), black_box(b"longer"));

        let ack_bytes = black_box(&ack).encode();
        let ack_rt = NveWireHelloAck::decode(black_box(&ack_bytes)).expect("decode ack");

        (h1, h2, bad_len, eq_ok, eq_neq, eq_len, ack_rt)
    });

    assert_eq!(
        allocs, 0,
        "parse_cert_hash_hex / constant_time_eq / HelloAck decode must perform 0 heap allocs, did {allocs}"
    );
    assert_eq!(h1, expected_hash);
    assert_eq!(h2, expected_hash);
    assert!(bad_len);
    assert!(eq_ok);
    assert!(!eq_neq);
    assert!(!eq_len);
    assert_eq!(ack_rt, ack);
}

#[test]
fn frame_ack_encode_decode_is_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut buf = [0u8; NVE_WIRE_HEADER_SIZE
        + nve_wire_core::FRAME_ACK_PAYLOAD_LEN
        + nve_wire_core::NVE_WIRE_TRAILER_SIZE];

    let ((seq, status, bad_len), allocs) = count_allocs(|| {
        let payload = nve_wire_core::encode_frame_ack_payload(
            black_box(1234),
            black_box(nve_wire_core::FRAME_ACK_STATUS_APPLIED),
        );
        let hdr = NveWireHeader {
            channel: NveWireChannel::Control,
            kind: NveWireKind::FrameAck,
            flags: NVE_WIRE_FLAG_XXH64,
            sequence: 7,
            payload_len: payload.len() as u32,
        };
        let n = nve_wire_core::encode_wire_frame_into_slice(hdr, &payload, &mut buf)
            .expect("encode slice");
        let frame = NveWireFrameRef::decode(black_box(&buf[..n]), DEFAULT_MAX_WIRE_FRAME_BYTES)
            .expect("decode");
        assert_eq!(frame.header.kind, NveWireKind::FrameAck);
        let (seq, status) =
            nve_wire_core::decode_frame_ack_payload(frame.payload).expect("payload");
        let bad_len = nve_wire_core::decode_frame_ack_payload(&[1, 2, 3]).is_err();
        (seq, status, bad_len)
    });

    assert_eq!(allocs, 0, "FrameAck encode/decode must be 0-alloc, did {allocs}");
    assert_eq!(seq, 1234);
    assert_eq!(status, nve_wire_core::FRAME_ACK_STATUS_APPLIED);
    assert!(bad_len);
}
