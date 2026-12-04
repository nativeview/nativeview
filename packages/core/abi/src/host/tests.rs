use super::*;

#[test]
fn host_callbacks_abi_layout_matches_c_header() {
    #[cfg(target_pointer_width = "64")]
    {
        assert_eq!(std::mem::size_of::<NvHostCallbacks>(), 24);
        assert_eq!(std::mem::offset_of!(NvHostCallbacks, host_ctx), 0);
        assert_eq!(std::mem::offset_of!(NvHostCallbacks, invoke), 8);
        assert_eq!(std::mem::offset_of!(NvHostCallbacks, channel_publish), 16);
    }
}

#[test]
fn host_status_roundtrips_all_discriminants() {
    for status in [
        NvHostStatus::Ok,
        NvHostStatus::Pending,
        NvHostStatus::BufferTooSmall,
        NvHostStatus::Unsupported,
        NvHostStatus::PermissionDenied,
        NvHostStatus::InvalidArg,
        NvHostStatus::NotFound,
        NvHostStatus::Cancelled,
        NvHostStatus::IoError,
        NvHostStatus::InternalError,
    ] {
        assert_eq!(NvHostStatus::from_i32(status.as_i32()), status);
    }
    assert_eq!(NvHostStatus::from_i32(-999), NvHostStatus::InternalError);
}

const TEST_SVC_A: u32 = 0x1001;
const TEST_SVC_B: u32 = 0x1002;
const TEST_SVC_C: u32 = 0x1003;

#[test]
fn host_event_batch_roundtrips_response_push_channel_with_8_byte_alignment() {
    let mut b = NvHostEventBatchBuilder::new();
    assert!(b.is_empty());
    b.push_response(TEST_SVC_A, 1, 42, NvHostStatus::Ok, b"hello")
        .expect("push response");
    b.push_push(TEST_SVC_B, 1, &[1u8; 12])
        .expect("push event");
    b.push_channel(99, true, b"").expect("push channel");
    b.push_response(TEST_SVC_C, 2, 77, NvHostStatus::Cancelled, b"")
        .expect("push cancelled response");

    let bytes = b.into_bytes();
    assert_eq!(bytes.len() % NV_HOST_BATCH_ALIGN, 0);

    let parsed = NvHostEventBatchRef::parse(&bytes).expect("parse valid batch");
    assert_eq!(parsed.count(), 4);
    let recs: Vec<NvHostEventRecord<'_>> = parsed.iter().collect();
    assert_eq!(recs.len(), 4);

    assert_eq!(recs[0].kind, NvHostEventKind::Response);
    assert_eq!(recs[0].service_id.raw(), TEST_SVC_A);
    assert_eq!(recs[0].method_or_event_or_channel, 1);
    assert_eq!(recs[0].request_id.raw(), 42);
    assert_eq!(recs[0].status, NvHostStatus::Ok);
    assert_eq!(recs[0].payload, b"hello");

    assert_eq!(recs[1].kind, NvHostEventKind::Push);
    assert_eq!(recs[1].service_id.raw(), TEST_SVC_B);
    assert_eq!(recs[1].method_or_event_or_channel, 1);
    assert_eq!(recs[1].payload, &[1u8; 12]);

    assert_eq!(recs[2].kind, NvHostEventKind::Channel);
    assert_eq!(recs[2].service_id.raw(), SERVICE_CHANNEL);
    assert_eq!(recs[2].method_or_event_or_channel, 99);
    assert!(recs[2].is_retained());
    assert!(recs[2].payload.is_empty());

    assert_eq!(recs[3].kind, NvHostEventKind::Response);
    assert_eq!(recs[3].status, NvHostStatus::Cancelled);
    assert_eq!(recs[3].request_id.raw(), 77);
}

#[test]
fn host_event_batch_stack_single_push_and_malformed_fuzz_rejection() {
    let payload = [0x11u8; 12];
    let mut stack = [0u8; 56];
    let encoded = encode_single_push_into(&mut stack, TEST_SVC_B, 1, &payload)
        .expect("encode 12-byte push into 56-byte stack buffer");
    assert_eq!(encoded.len(), 56);
    let parsed = NvHostEventBatchRef::parse(encoded).expect("parse stack batch");
    assert_eq!(parsed.count(), 1);
    let rec = parsed.iter().next().expect("one record");
    assert_eq!(rec.kind, NvHostEventKind::Push);
    assert_eq!(rec.service_id.raw(), TEST_SVC_B);
    assert_eq!(rec.method_or_event_or_channel, 1);
    assert_eq!(rec.payload, &payload);

    // Reject too-short, bad magic, bad version, trailing bytes, invalid kind, truncated payloads.
    assert_eq!(
        NvHostEventBatchRef::parse(&[]),
        Err(NvHostBatchError::TooShort)
    );
    assert_eq!(
        NvHostEventBatchRef::parse(&[0u8; 12]),
        Err(NvHostBatchError::BadMagic)
    );
    let mut bad_ver = stack;
    bad_ver[4..6].copy_from_slice(&2u16.to_le_bytes());
    assert_eq!(
        NvHostEventBatchRef::parse(&bad_ver),
        Err(NvHostBatchError::UnsupportedVersion(2))
    );
    let mut bad_kind = stack;
    bad_kind[8] = 9;
    assert_eq!(
        NvHostEventBatchRef::parse(&bad_kind),
        Err(NvHostBatchError::InvalidKind { index: 0, raw: 9 })
    );
    let mut with_trailing = stack.to_vec();
    with_trailing.push(0);
    assert_eq!(
        NvHostEventBatchRef::parse(&with_trailing),
        Err(NvHostBatchError::TrailingBytes(1))
    );
    for trunc in 0..stack.len() {
        assert!(
            NvHostEventBatchRef::parse(&stack[..trunc]).is_err(),
            "truncated len {trunc} must be rejected"
        );
    }

    // Deterministic fuzz sweep over pseudo-random mutated headers/payloads: must never panic.
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut fuzz_buf = [0u8; 128];
    for case in 0..512u32 {
        let len = (case as usize) % fuzz_buf.len();
        for b in &mut fuzz_buf[..len] {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (seed >> 56) as u8;
        }
        if case % 3 == 0 && len >= 8 {
            fuzz_buf[0..4].copy_from_slice(&NV_HOST_BATCH_MAGIC);
            fuzz_buf[4..6].copy_from_slice(&NV_HOST_BATCH_VERSION.to_le_bytes());
        }
        if let Ok(valid) = NvHostEventBatchRef::parse(&fuzz_buf[..len]) {
            assert_eq!(valid.iter().count(), usize::from(valid.count()));
        }
    }
}
