use crate::{
    constant_time_eq, format_cert_hash_hex, format_wire_uri, parse_cert_hash_hex, parse_wire_uri,
    NveWireChannel, NveWireClientSession, NveWireClientState, NveWireError, NveWireFrame,
    NveWireFrameRef, NveWireHeader, NveWireHello, NveWireHelloAck, NveWireIngestOutcome,
    NveWireKind, NveWireRejectReason, NveWireTransportKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
    NVE_WIRE_FLAG_XXH64, NVE_WIRE_HEADER_SIZE,
};

#[test]
fn wire_frame_roundtrip_and_xxh64_corruption_rejection() {
    let payload = b"direct-command-buffer-delta-bytes".to_vec();
    let frame = NveWireFrame::new(NveWireKind::CommandDelta, 42, payload.clone());
    assert_eq!(frame.channel, NveWireChannel::UiScene);
    assert_ne!(frame.flags & NVE_WIRE_FLAG_XXH64, 0);

    let encoded = frame.encode().expect("encode");
    assert_eq!(encoded.len(), NVE_WIRE_HEADER_SIZE + payload.len() + 8);

    let decoded = NveWireFrameRef::decode(&encoded, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode");
    assert_eq!(decoded.header.channel, NveWireChannel::UiScene);
    assert_eq!(decoded.header.kind, NveWireKind::CommandDelta);
    assert_eq!(decoded.header.sequence, 42);
    assert_eq!(decoded.payload, payload.as_slice());

    // Flip 1 bit in payload -> XXH64 checksum must fail.
    let mut corrupted = encoded.clone();
    corrupted[NVE_WIRE_HEADER_SIZE + 3] ^= 0x01;
    assert!(matches!(
        NveWireFrameRef::decode(&corrupted, DEFAULT_MAX_WIRE_FRAME_BYTES),
        Err(NveWireError::ChecksumMismatch { .. })
    ));

    // SceneKeyframe (`NVE2` keyframe) carries the outer XXH64 integrity trailer by default.
    let kf = NveWireFrame::new(NveWireKind::SceneKeyframe, 1, vec![0xAA; 64]);
    let mut kf_bytes = kf.encode().unwrap();
    assert_eq!(kf_bytes.len(), NVE_WIRE_HEADER_SIZE + 64 + 8);
    assert!(NveWireFrameRef::decode(&kf_bytes, DEFAULT_MAX_WIRE_FRAME_BYTES)
        .unwrap()
        .header
        .has_xxh64());
    kf_bytes[NVE_WIRE_HEADER_SIZE + 4] ^= 0x01;
    assert!(matches!(
        NveWireFrameRef::decode(&kf_bytes, DEFAULT_MAX_WIRE_FRAME_BYTES),
        Err(NveWireError::ChecksumMismatch { .. })
    ));
}

#[test]
fn wire_header_enforces_max_frame_bytes_before_allocation() {
    let mut fake_header = [0u8; NVE_WIRE_HEADER_SIZE];
    fake_header[0..2].copy_from_slice(b"NW");
    fake_header[2] = 2;
    fake_header[3] = NveWireChannel::UiScene as u8;
    fake_header[4] = NveWireKind::CommandDelta as u8;
    fake_header[12..16].copy_from_slice(&(100_000_000u32).to_le_bytes());

    assert!(matches!(
        NveWireHeader::decode(&fake_header, 1024 * 1024),
        Err(NveWireError::FrameTooLarge { len: 100_000_000, .. })
    ));
}

#[test]
fn handshake_uri_and_session_roundtrip() {
    let hello = NveWireHello::new("nve_secret_bearer_token", "ios-test-client");
    let encoded_hello = hello.encode().unwrap();
    let decoded_hello = NveWireHello::decode(&encoded_hello).unwrap();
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
    assert_eq!(parsed.transport, NveWireTransportKind::Auto);

    let mut session = NveWireClientSession::new("tok-xyz", "wasm");
    let _hello_frame = session.build_hello().unwrap();
    assert_eq!(*session.state(), NveWireClientState::Connecting);

    let ack_frame = NveWireFrame::new(
        NveWireKind::HelloAck,
        1,
        NveWireHelloAck {
            session_id: 77,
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
        NveWireIngestOutcome::Connected { session_id: 77, .. }
    ));
    assert!(session.is_connected());
    assert_eq!(session.session_id(), Some(77));

    let ping_frame = NveWireFrame::new(NveWireKind::Ping, 2, b"ping!".to_vec())
        .encode()
        .unwrap();
    assert_eq!(
        session.ingest_frame_bytes(&ping_frame).unwrap(),
        NveWireIngestOutcome::Ping
    );
    let pong = session.pop_outbound().expect("auto pong enqueued");
    assert_eq!(
        NveWireFrameRef::decode(&pong, DEFAULT_MAX_WIRE_FRAME_BYTES)
            .unwrap()
            .header
            .kind,
        NveWireKind::Pong
    );

    let reject_frame = NveWireFrame::new(
        NveWireKind::Reject,
        3,
        NveWireRejectReason::Unauthorized.encode("bad bearer token"),
    )
    .encode()
    .unwrap();
    assert!(matches!(
        session.ingest_frame_bytes(&reject_frame).unwrap(),
        NveWireIngestOutcome::Rejected {
            reason: NveWireRejectReason::Unauthorized,
            ..
        }
    ));

    // Non-zero reserved bytes in Reject and HelloAck must be strictly rejected.
    let mut bad_reject = NveWireRejectReason::ServerBusy.encode("busy");
    bad_reject[1] = 0x7F;
    assert_eq!(
        NveWireRejectReason::decode(&bad_reject),
        Err(NveWireError::NonZeroReserved(0x7F))
    );

    let mut bad_ack = NveWireHelloAck {
        session_id: 9,
        schema_version: 2,
        server_capabilities: 0x0F,
    }
    .encode();
    bad_ack[6] = 0x01;
    assert_eq!(
        NveWireHelloAck::decode(&bad_ack),
        Err(NveWireError::NonZeroReserved(0x01))
    );

    // Zero session_id or mismatched schema_version in HelloAck must be rejected by session.
    let mut bad_session = NveWireClientSession::new("tok-xyz", "wasm");
    let _ = bad_session.build_hello().unwrap();
    let zero_sid_ack = NveWireFrame::new(
        NveWireKind::HelloAck,
        1,
        NveWireHelloAck {
            session_id: 0,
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
        Err(NveWireError::InvalidPayload(_))
    ));
    let bad_schema_ack = NveWireFrame::new(
        NveWireKind::HelloAck,
        2,
        NveWireHelloAck {
            session_id: 10,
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
        Err(NveWireError::InvalidPayload(_))
    ));
}

#[test]
fn transport_kind_u8_round_trips_and_unknown_reads_as_auto() {
    for kind in [
        NveWireTransportKind::Auto,
        NveWireTransportKind::Quic,
        NveWireTransportKind::WebTransport,
        NveWireTransportKind::Wss,
        NveWireTransportKind::Ws,
    ] {
        assert_eq!(NveWireTransportKind::from_u8(kind as u8), kind);
    }
    assert_eq!(NveWireTransportKind::from_u8(5), NveWireTransportKind::Auto);
    assert_eq!(NveWireTransportKind::from_u8(u8::MAX), NveWireTransportKind::Auto);
}
