use crate::{
    constant_time_eq, format_cert_hash_hex, format_wire_uri, parse_cert_hash_hex, parse_wire_uri,
    NvWireChannel, NvWireClientSession, NvWireClientState, NvWireError, NvWireFrame,
    NvWireFrameRef, NvWireHeader, NvWireHello, NvWireHelloAck, NvWireIngestOutcome,
    NvWireKind, NvWireRejectReason, NvWireTransportKind, WireSessionId,
    DEFAULT_MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_XXH64, NV_WIRE_HEADER_SIZE,
};

#[test]
fn wire_frame_roundtrip_and_xxh64_corruption_rejection() {
    let payload = b"direct-command-buffer-delta-bytes".to_vec();
    let frame = NvWireFrame::new(NvWireKind::CommandDelta, 42, payload.clone());
    assert_eq!(frame.channel, NvWireChannel::UiScene);
    assert_ne!(frame.flags & NV_WIRE_FLAG_XXH64, 0);

    let encoded = frame.encode().expect("encode");
    assert_eq!(encoded.len(), NV_WIRE_HEADER_SIZE + payload.len() + 8);

    let decoded = NvWireFrameRef::decode(&encoded, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode");
    assert_eq!(decoded.header.channel, NvWireChannel::UiScene);
    assert_eq!(decoded.header.kind, NvWireKind::CommandDelta);
    assert_eq!(decoded.header.sequence, 42);
    assert_eq!(decoded.payload, payload.as_slice());

    // Flip 1 bit in payload -> XXH64 checksum must fail.
    let mut corrupted = encoded.clone();
    corrupted[NV_WIRE_HEADER_SIZE + 3] ^= 0x01;
    assert!(matches!(
        NvWireFrameRef::decode(&corrupted, DEFAULT_MAX_WIRE_FRAME_BYTES),
        Err(NvWireError::ChecksumMismatch { .. })
    ));

    // SceneKeyframe (`NV02` keyframe) carries the outer XXH64 integrity trailer by default.
    let kf = NvWireFrame::new(NvWireKind::SceneKeyframe, 1, vec![0xAA; 64]);
    let mut kf_bytes = kf.encode().unwrap();
    assert_eq!(kf_bytes.len(), NV_WIRE_HEADER_SIZE + 64 + 8);
    assert!(NvWireFrameRef::decode(&kf_bytes, DEFAULT_MAX_WIRE_FRAME_BYTES)
        .unwrap()
        .header
        .has_xxh64());
    kf_bytes[NV_WIRE_HEADER_SIZE + 4] ^= 0x01;
    assert!(matches!(
        NvWireFrameRef::decode(&kf_bytes, DEFAULT_MAX_WIRE_FRAME_BYTES),
        Err(NvWireError::ChecksumMismatch { .. })
    ));
}

#[test]
fn wire_header_enforces_max_frame_bytes_before_allocation() {
    let mut fake_header = [0u8; NV_WIRE_HEADER_SIZE];
    fake_header[0..2].copy_from_slice(b"NW");
    fake_header[2] = 2;
    fake_header[3] = NvWireChannel::UiScene as u8;
    fake_header[4] = NvWireKind::CommandDelta as u8;
    fake_header[12..16].copy_from_slice(&(100_000_000u32).to_le_bytes());

    assert!(matches!(
        NvWireHeader::decode(&fake_header, 1024 * 1024),
        Err(NvWireError::FrameTooLarge { len: 100_000_000, .. })
    ));
}

#[test]
fn handshake_uri_and_session_roundtrip() {
    let hello = NvWireHello::new("nv_secret_bearer_token", "ios-test-client");
    let encoded_hello = hello.encode().unwrap();
    let decoded_hello = NvWireHello::decode(&encoded_hello).unwrap();
    assert_eq!(decoded_hello, hello);
    assert!(constant_time_eq(b"secret-123", b"secret-123"));
    assert!(!constant_time_eq(b"secret-123", b"secret-124"));
    assert!(!constant_time_eq(b"short", b"longer"));

    let hash = [0xABu8; 32];
    let hex = format_cert_hash_hex(&hash);
    assert_eq!(parse_cert_hash_hex(&hex).unwrap(), hash);

    let uri_str = format_wire_uri("127.0.0.1", 8091, 8092, "tok-xyz", Some(&hash), 393, 852);
    let parsed = parse_wire_uri(&uri_str).unwrap();
    assert_eq!(parsed.host, "127.0.0.1");
    assert_eq!(parsed.quic_port, Some(8091));
    assert_eq!(parsed.wss_port, Some(8092));
    assert_eq!(parsed.token, "tok-xyz");
    assert_eq!(parsed.cert_sha256, Some(hash));
    assert_eq!(parsed.transport, NvWireTransportKind::Auto);

    let mut session = NvWireClientSession::new("tok-xyz", "wasm");
    let _hello_frame = session.build_hello().unwrap();
    assert_eq!(*session.state(), NvWireClientState::Connecting);

    let ack_frame = NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: WireSessionId(77),
            schema_version: 2,
            server_capabilities: 0x0F,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .unwrap();
    assert!(matches!(
        session.ingest_frame_bytes(&ack_frame).unwrap(),
        NvWireIngestOutcome::Connected { session_id: 77, .. }
    ));
    assert!(session.is_connected());
    assert_eq!(session.session_id(), Some(77));

    let ping_frame = NvWireFrame::new(NvWireKind::Ping, 2, b"ping!".to_vec())
        .encode()
        .unwrap();
    assert_eq!(
        session.ingest_frame_bytes(&ping_frame).unwrap(),
        NvWireIngestOutcome::Ping
    );
    let pong = session.pop_outbound().expect("auto pong enqueued");
    assert_eq!(
        NvWireFrameRef::decode(&pong, DEFAULT_MAX_WIRE_FRAME_BYTES)
            .unwrap()
            .header
            .kind,
        NvWireKind::Pong
    );

    let reject_frame = NvWireFrame::new(
        NvWireKind::Reject,
        3,
        NvWireRejectReason::Unauthorized.encode("bad bearer token"),
    )
    .encode()
    .unwrap();
    assert!(matches!(
        session.ingest_frame_bytes(&reject_frame).unwrap(),
        NvWireIngestOutcome::Rejected {
            reason: NvWireRejectReason::Unauthorized,
            ..
        }
    ));

    // Non-zero reserved bytes in Reject and HelloAck must be strictly rejected.
    let mut bad_reject = NvWireRejectReason::ServerBusy.encode("busy");
    bad_reject[1] = 0x7F;
    assert_eq!(
        NvWireRejectReason::decode(&bad_reject),
        Err(NvWireError::NonZeroReserved(0x7F))
    );

    let mut bad_ack = NvWireHelloAck {
        session_id: WireSessionId(9),
        schema_version: 2,
        server_capabilities: 0x0F,
    }
    .encode();
    bad_ack[6] = 0x01;
    assert_eq!(
        NvWireHelloAck::decode(&bad_ack),
        Err(NvWireError::NonZeroReserved(0x01))
    );

    // Zero session_id or mismatched schema_version in HelloAck must be rejected by session.
    let mut bad_session = NvWireClientSession::new("tok-xyz", "wasm");
    let _ = bad_session.build_hello().unwrap();
    let zero_sid_ack = NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: WireSessionId(0),
            schema_version: 2,
            server_capabilities: 0,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .unwrap();
    assert!(matches!(
        bad_session.ingest_frame_bytes(&zero_sid_ack),
        Err(NvWireError::InvalidPayload(_))
    ));
    let bad_schema_ack = NvWireFrame::new(
        NvWireKind::HelloAck,
        2,
        NvWireHelloAck {
            session_id: WireSessionId(10),
            schema_version: 99,
            server_capabilities: 0,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .unwrap();
    assert!(matches!(
        bad_session.ingest_frame_bytes(&bad_schema_ack),
        Err(NvWireError::InvalidPayload(_))
    ));
}

#[test]
fn transport_kind_u8_round_trips_and_unknown_reads_as_auto() {
    for kind in [
        NvWireTransportKind::Auto,
        NvWireTransportKind::Quic,
        NvWireTransportKind::WebTransport,
        NvWireTransportKind::Wss,
        NvWireTransportKind::Ws,
    ] {
        assert_eq!(NvWireTransportKind::from_u8(kind as u8), kind);
    }
    assert_eq!(NvWireTransportKind::from_u8(5), NvWireTransportKind::Auto);
    assert_eq!(NvWireTransportKind::from_u8(u8::MAX), NvWireTransportKind::Auto);
}

#[test]
fn dispatch_outcome_roundtrip_validation_and_session_ingest() {
    use crate::{
        decode_dispatch_outcome_payload, encode_dispatch_outcome_frame,
        encode_dispatch_outcome_payload, DISPATCH_OUTCOME_PAYLOAD_LEN, DISPATCH_OUTCOME_WIRE_LEN,
    };
    use nativeview_abi::{DispatchResult, KeyOutcome};

    let all_flags = DispatchResult::from_parts(true, true, KeyOutcome::DefaultPrevented).with_default_prevented(true);
    let payload = encode_dispatch_outcome_payload(42, all_flags);
    assert_eq!(payload.len(), DISPATCH_OUTCOME_PAYLOAD_LEN);
    assert_eq!(
        decode_dispatch_outcome_payload(&payload).expect("decode payload"),
        (42, all_flags)
    );

    let wire = encode_dispatch_outcome_frame(7, 42, all_flags).expect("encode frame");
    assert_eq!(wire.len(), DISPATCH_OUTCOME_WIRE_LEN);
    let decoded =
        NvWireFrameRef::decode(&wire, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode frame");
    assert_eq!(decoded.header.kind, NvWireKind::DispatchOutcome);
    assert_eq!(decoded.header.channel, NvWireChannel::Control);
    assert_eq!(decoded.header.sequence, 7);
    assert_eq!(
        decode_dispatch_outcome_payload(decoded.payload).expect("decode frame payload"),
        (42, all_flags)
    );

    // Corrupt trailer fails XXH64 checksum.
    let mut corrupt = wire;
    corrupt[NV_WIRE_HEADER_SIZE] ^= 0x80;
    assert!(matches!(
        NvWireFrameRef::decode(&corrupt, DEFAULT_MAX_WIRE_FRAME_BYTES),
        Err(NvWireError::ChecksumMismatch { .. })
    ));

    // Wrong length & unknown reserved bits are rejected.
    assert!(matches!(
        decode_dispatch_outcome_payload(&[1, 2, 3]),
        Err(NvWireError::InvalidPayload(_))
    ));
    let mut bad_bits = [0u8; DISPATCH_OUTCOME_PAYLOAD_LEN];
    bad_bits[4..8].copy_from_slice(&(1u32 << 5).to_le_bytes());
    assert!(matches!(
        decode_dispatch_outcome_payload(&bad_bits),
        Err(NvWireError::InvalidPayload(_))
    ));

    // Contradictory UNCONSUMED_KEY | KEY_DEFAULT_PREVENTED flags are rejected.
    let mut contradictory = [0u8; DISPATCH_OUTCOME_PAYLOAD_LEN];
    contradictory[4..8].copy_from_slice(
        &(DispatchResult::UNCONSUMED_KEY | DispatchResult::KEY_DEFAULT_PREVENTED)
            .bits()
            .to_le_bytes(),
    );
    assert!(matches!(
        decode_dispatch_outcome_payload(&contradictory),
        Err(NvWireError::InvalidPayload(_))
    ));

    // Sans-I/O client session ingests DispatchOutcome into typed event.
    let mut session = NvWireClientSession::new("tok", "native-client");
    let _ = session.build_hello().expect("build hello");
    let close_only = DispatchResult::CLOSE_REQUEST | DispatchResult::UNCONSUMED_KEY;
    let frame = encode_dispatch_outcome_frame(9, 123, close_only).expect("encode outcome");
    assert_eq!(
        session.ingest_frame_bytes(&frame).expect("ingest outcome"),
        NvWireIngestOutcome::DispatchOutcome {
            event_sequence: 123,
            outcome: close_only,
        }
    );
}
