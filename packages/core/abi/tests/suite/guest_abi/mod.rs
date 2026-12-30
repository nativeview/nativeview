//! Unit tests for the `nv_guest` v1 WASM ABI header, lossless `TickDemand` bit-packing, and
//! compact binary codecs (`packages/core/abi`).

mod transport;

use nativeview_abi::codec::CodecError;
use nativeview_abi::{
    decode_pointer_captures, decode_pointer_captures_with, decode_publish_overrides,
    decode_publish_overrides_with, encode_pointer_captures, encode_publish_overrides,
    pack_wasm_slice, unpack_wasm_slice, GuestTickDemand, GuestTickResult, NodeId, NvGuestAbiInfo,
    NvParamOverride, NvPointerCaptureRequest, NvPublishOverride, NV_GUEST_ABI_INFO_BYTES,
    NV_GUEST_ABI_VERSION, NV_GUEST_POINTER_CAPTURE_RECORD_BYTES, NV_OVERRIDE_ALL_MASK,
    NV_OVERRIDE_BACKGROUND, NV_OVERRIDE_BORDER_COLOR, NV_OVERRIDE_BORDER_RADIUS,
    NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_MIX_BLEND_MODE, NV_OVERRIDE_MIX_BLEND_MODE_SHIFT,
    NV_OVERRIDE_OPACITY, NV_OVERRIDE_RECT, NV_OVERRIDE_RES_BORDER_SHAPE, NV_OVERRIDE_RES_FIELDS,
    NV_OVERRIDE_RES_FILTER, NV_OVERRIDE_RES_MASK_IMAGE, NV_OVERRIDE_RES_MAX_WORDS,
    NV_OVERRIDE_ROTATE_DEG, NV_OVERRIDE_SCALE_X, NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_TEXT_COLOR,
    NV_OVERRIDE_TOP_LAYER_PROMOTE, NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_TRANSLATE_X,
    NV_OVERRIDE_TRANSLATE_Y, NV_PARAM_OVERRIDE_KIND_MAX, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH, NV_SETTLED_ALL_MASK, NV_SETTLED_PARAMS,
    NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
    ResourceOverrideRecord, ResourceOverrideSlice,
};
use nativeview_test_support::count_allocs;

#[test]
fn guest_abi_info_roundtrip_and_hostile_lengths() {
    let info = NvGuestAbiInfo::new(0xDEAD_BEEF_CAFE_BABE);
    assert_eq!(info.abi_version, NV_GUEST_ABI_VERSION);
    assert_eq!(info.flags, 0);
    let bytes = info.to_le_bytes();
    assert_eq!(bytes.len(), NV_GUEST_ABI_INFO_BYTES);
    assert_eq!(NvGuestAbiInfo::from_le_bytes(&bytes), Ok(info));

    let flagged = NvGuestAbiInfo {
        abi_version: 1,
        flags: 0x0000_0005,
        table_schema_hash: 0x0123_4567_89AB_CDEF,
    };
    assert_eq!(
        NvGuestAbiInfo::from_le_bytes(&flagged.to_le_bytes()),
        Ok(flagged)
    );

    assert_eq!(
        NvGuestAbiInfo::from_le_bytes(&bytes[..15]),
        Err(CodecError::Truncated {
            needed: 16,
            remaining: 15,
        })
    );
    let mut extended = bytes.to_vec();
    extended.push(0);
    assert_eq!(
        NvGuestAbiInfo::from_le_bytes(&extended),
        Err(CodecError::TrailingBytes(1))
    );
}

#[test]
fn tick_demand_bit_packing_lossless_and_edge_cases() {
    let demands = [
        (GuestTickDemand::Idle, GuestTickDemand::Idle),
        (GuestTickDemand::NextFrame, GuestTickDemand::NextFrame),
        (GuestTickDemand::AfterMs(0), GuestTickDemand::NextFrame),
        (GuestTickDemand::AfterMs(1), GuestTickDemand::AfterMs(1)),
        (GuestTickDemand::AfterMs(16), GuestTickDemand::AfterMs(16)),
        (
            GuestTickDemand::AfterMs(60_000),
            GuestTickDemand::AfterMs(60_000),
        ),
        (
            GuestTickDemand::AfterMs(u32::MAX),
            GuestTickDemand::AfterMs(u32::MAX),
        ),
    ];

    for &(input_demand, expected_demand) in &demands {
        for dirty in [false, true] {
            for has_overrides in [false, true] {
                let res = GuestTickResult {
                    demand: input_demand,
                    dirty,
                    has_overrides,
                };
                let packed = res.pack();
                let unpacked = GuestTickResult::unpack(packed).expect("valid packed tick result");
                assert_eq!(
                    unpacked,
                    GuestTickResult {
                        demand: expected_demand,
                        dirty,
                        has_overrides,
                    }
                );
            }
        }
    }

    let raw = GuestTickResult {
        demand: GuestTickDemand::AfterMs(0x1234_5678),
        dirty: true,
        has_overrides: true,
    }
    .pack();
    assert_eq!(raw & 0x3, 2);
    assert_eq!((raw >> 2) & 1, 1);
    assert_eq!((raw >> 3) & 1, 1);
    assert_eq!((raw >> 8) as u32, 0x1234_5678);

    assert!(matches!(
        GuestTickResult::unpack(3),
        Err(CodecError::BadEnum {
            ty: "GuestTickDemand",
            raw: 3
        })
    ));
    assert!(matches!(
        GuestTickResult::unpack(1 << 4),
        Err(CodecError::NonZeroReserved(_))
    ));
    assert!(matches!(
        GuestTickResult::unpack(1u64 << 40),
        Err(CodecError::NonZeroReserved(_))
    ));
    assert!(matches!(
        GuestTickResult::unpack(100u64 << 8),
        Err(CodecError::NonZeroReserved(100))
    ));
    assert!(matches!(
        GuestTickResult::unpack(1 | (100u64 << 8)),
        Err(CodecError::NonZeroReserved(100))
    ));
    assert_eq!(
        GuestTickResult::unpack(2),
        Ok(GuestTickResult {
            demand: GuestTickDemand::NextFrame,
            dirty: false,
            has_overrides: false,
        })
    );

    assert_eq!(pack_wasm_slice(0xDEAD_BEEF, 0), 0);
    assert_eq!(unpack_wasm_slice(0), (0, 0));
    let packed_slice = pack_wasm_slice(0x1234_5678, 0x9ABC_DEF0);
    assert_eq!(unpack_wasm_slice(packed_slice), (0x1234_5678, 0x9ABC_DEF0));
}

#[test]
fn pointer_capture_codec_roundtrip_zero_alloc_and_hostile_vectors() {
    let mut buf = Vec::new();
    encode_pointer_captures(&[], &mut buf).unwrap();
    assert!(buf.is_empty());
    assert_eq!(decode_pointer_captures(&[]), Ok(Vec::new()));

    let records = vec![
        NvPointerCaptureRequest {
            node: NodeId::new(7, 1),
            id: 1,
            kind: NV_POINTER_TYPE_MOUSE,
            capture: 1,
            _pad: 0,
        },
        NvPointerCaptureRequest {
            node: NodeId::NULL,
            id: 42,
            kind: NV_POINTER_TYPE_TOUCH,
            capture: 0,
            _pad: 0,
        },
        NvPointerCaptureRequest {
            node: NodeId::new(99, 2),
            id: 3,
            kind: NV_POINTER_TYPE_PEN,
            capture: nativeview_abi::ffi::NV_CAPTURE_CLAIM,
            _pad: 0,
        },
    ];
    encode_pointer_captures(&records, &mut buf).unwrap();
    assert_eq!(buf.len(), 4 + 3 * NV_GUEST_POINTER_CAPTURE_RECORD_BYTES);
    assert_eq!(decode_pointer_captures(&buf), Ok(records.clone()));

    let mut visited = 0usize;
    let (_, allocs) = count_allocs(|| {
        decode_pointer_captures_with(&buf, |_rec| {
            visited += 1;
        })
        .unwrap();
    });
    assert_eq!(visited, 3);
    assert_eq!(allocs, 0, "decode_pointer_captures_with must not allocate");

    let too_many = (11u32).to_le_bytes();
    assert!(matches!(
        decode_pointer_captures(&too_many),
        Err(CodecError::LenOverflow { len: 11, .. })
    ));
    assert!(matches!(
        decode_pointer_captures(&buf[..buf.len() - 1]),
        Err(CodecError::Truncated { .. })
    ));
    let mut with_trailing = buf.clone();
    with_trailing.push(0);
    assert_eq!(
        decode_pointer_captures(&with_trailing),
        Err(CodecError::TrailingBytes(1))
    );

    let mut bad_kind = buf.clone();
    bad_kind[4 + NV_GUEST_POINTER_CAPTURE_RECORD_BYTES + 8] = 9;
    let mut emitted = 0usize;
    let err = decode_pointer_captures_with(&bad_kind, |_| emitted += 1);
    assert!(matches!(
        err,
        Err(CodecError::BadEnum {
            ty: "PointerType",
            raw: 9
        })
    ));
    assert_eq!(emitted, 0);

    let mut bad_cap = buf.clone();
    bad_cap[4 + 9] = 3;
    assert_eq!(
        decode_pointer_captures(&bad_cap),
        Err(CodecError::BadEnum { ty: "PointerCapture", raw: 3 })
    );

    let bad_pad = [NvPointerCaptureRequest {
        _pad: 1,
        ..records[0]
    }];
    assert!(matches!(
        encode_pointer_captures(&bad_pad, &mut buf),
        Err(CodecError::NonZeroReserved(1))
    ));
    assert!(buf.is_empty());
}

#[test]
fn publish_override_codec_compact_roundtrip_zero_alloc_and_hostile() {
    let mut buf = Vec::new();
    encode_publish_overrides(&[], &[], ResourceOverrideSlice::default(), &[], &mut buf).unwrap();
    assert!(buf.is_empty());
    let empty = decode_publish_overrides(&[]).unwrap();
    assert!(empty.overrides.is_empty() && empty.settled.is_empty() && empty.params.is_empty());

    let opacity_only = NvPublishOverride {
        node_id: NodeId::new(10, 1),
        mask: NV_OVERRIDE_OPACITY,
        opacity: 0.42,
        scale_x: 1.0,
        scale_y: 1.0,
        origin_x: 0.5,
        origin_y: 0.5,
        perspective_origin_x: 0.5,
        perspective_origin_y: 0.5,
        ..NvPublishOverride::default()
    };
    encode_publish_overrides(&[opacity_only], &[], ResourceOverrideSlice::default(), &[], &mut buf).unwrap();
    assert_eq!(buf.len(), 28);
    let decoded_opacity = decode_publish_overrides(&buf).unwrap();
    assert_eq!(decoded_opacity.overrides, vec![opacity_only]);
    assert!(decoded_opacity.settled.is_empty());
    assert!(decoded_opacity.params.is_empty());

    let per_channel = NvPublishOverride {
        node_id: NodeId::new(11, 2),
        mask: NV_OVERRIDE_TRANSLATE_X
            | NV_OVERRIDE_TRANSLATE_Y
            | NV_OVERRIDE_SCALE_X
            | NV_OVERRIDE_SCALE_Y
            | NV_OVERRIDE_ROTATE_DEG
            | NV_OVERRIDE_TOP_LAYER_PROMOTE,
        opacity: 1.0,
        translate_x: -12.5,
        translate_y: 0.0,
        scale_x: 1.25,
        scale_y: 0.75,
        rotate_deg: 45.0,
        origin_x: 0.5,
        origin_y: 0.5,
        perspective_origin_x: 0.5,
        perspective_origin_y: 0.5,
        ..NvPublishOverride::default()
    };
    let mut per_channel_neg_zero = per_channel;
    per_channel_neg_zero.translate_y = -0.0;

    let full_all = NvPublishOverride {
        node_id: NodeId::new(12, 3),
        mask: NV_OVERRIDE_BACKGROUND
            | NV_OVERRIDE_BORDER_COLOR
            | NV_OVERRIDE_BORDER_RADIUS
            | NV_OVERRIDE_OPACITY
            | NV_OVERRIDE_TEXT_COLOR
            | NV_OVERRIDE_TRANSFORM
            | NV_OVERRIDE_RECT
            | NV_OVERRIDE_CLIP_RECT
            | NV_OVERRIDE_TOP_LAYER_PROMOTE
            | NV_OVERRIDE_MIX_BLEND_MODE,
        background: 0xFF11_2233,
        border_color: 0xAABB_CCDD,
        border_radius: 12.0,
        opacity: 0.85,
        text_color: 0x00FF_EE11,
        translate_x: 10.0,
        translate_y: 20.0,
        scale_x: 2.0,
        scale_y: 3.0,
        rotate_deg: -90.0,
        origin_x: 0.25,
        origin_y: 0.75,
        rect_x: 1.0,
        rect_y: 2.0,
        rect_width: 300.0,
        rect_height: 400.0,
        clip_x: 4.0,
        clip_y: 5.0,
        clip_width: 100.0,
        clip_height: 150.0,
        clip_radius: 8.0,
        rotate_x: 15.0,
        rotate_y: 180.0,
        translate_z: 32.0,
        perspective: 800.0,
        perspective_origin_x: 0.25,
        perspective_origin_y: 0.75,
        transform_flags: 3 | (16 << NV_OVERRIDE_MIX_BLEND_MODE_SHIFT),
        skew_x: 12.5,
        skew_y: -6.0,
    };
    let settled = vec![
        (NodeId::new(20, 1), NV_SETTLED_VISUAL | NV_SETTLED_TRANSFORM),
        (NodeId::new(21, 1), NV_SETTLED_TYPOGRAPHY | NV_SETTLED_RECT | NV_SETTLED_PARAMS),
        (NodeId::new(22, 1), NV_SETTLED_ALL_MASK),
    ];
    let words: Vec<u32> = (0..30).map(|i| 0x1000 + i).collect();
    let records = [
        ResourceOverrideRecord { node: NodeId::new(12, 3), field: NV_OVERRIDE_RES_BORDER_SHAPE, kind: 7, start: 0, len: 17 },
        ResourceOverrideRecord { node: NodeId::new(13, 1), field: NV_OVERRIDE_RES_FILTER, kind: 9, start: 17, len: 9 },
        ResourceOverrideRecord { node: NodeId::new(14, 1), field: NV_OVERRIDE_RES_MASK_IMAGE, kind: 11, start: 26, len: 4 },
    ];
    let resources = ResourceOverrideSlice { records: &records, words: &words };
    let params = [
        NvParamOverride::f32(NodeId::new(12, 3), 0xAA, 1.5),
        NvParamOverride::color_rgba(NodeId::new(12, 3), 0xBB, [-0.5, 0.25, 2.0, 1.0]),
        NvParamOverride::i32(NodeId::new(14, 1), 0xCC, -1),
    ];
    encode_publish_overrides(&[per_channel_neg_zero, full_all], &settled, resources, &params, &mut buf).unwrap();
    let decoded = decode_publish_overrides(&buf).unwrap();
    assert_eq!(decoded.overrides, vec![per_channel, full_all]);
    assert_eq!(decoded.overrides[0].translate_y.to_bits(), 0.0f32.to_bits());
    assert_eq!(decoded.settled, settled);
    assert_eq!(decoded.resources, records);
    assert_eq!(decoded.resource_words, words);
    assert_eq!(decoded.params.len(), 3);
    assert_eq!(decoded.params[0], params[0]);
    assert_eq!(decoded.params[1].values, [0.0, 0.25, 1.0, 1.0]);
    assert_eq!(decoded.params[2].as_i32(), -1);

    let (mut ov_seen, mut st_seen, mut res_seen, mut param_seen) = (0usize, 0usize, 0usize, 0usize);
    let (_, allocs) = count_allocs(|| {
        decode_publish_overrides_with(
            &buf,
            |_| ov_seen += 1,
            |_, _| st_seen += 1,
            |r| res_seen += r.len() as usize,
            |_| param_seen += 1,
        )
        .unwrap();
    });
    assert_eq!((ov_seen, st_seen, res_seen, param_seen), (2, 3, 30, 3));
    assert_eq!(allocs, 0, "decode_publish_overrides_with must not allocate");

    let bad_mask_ov = NvPublishOverride {
        mask: NV_OVERRIDE_ALL_MASK + 1,
        ..opacity_only
    };
    assert!(matches!(
        encode_publish_overrides(&[bad_mask_ov], &[], ResourceOverrideSlice::default(), &[], &mut buf),
        Err(CodecError::NonZeroReserved(_))
    ));
    let mut bad_wire = Vec::new();
    bad_wire.extend_from_slice(&1u32.to_le_bytes());
    bad_wire.extend_from_slice(&0u32.to_le_bytes());
    bad_wire.extend_from_slice(&0u32.to_le_bytes());
    bad_wire.extend_from_slice(&0u32.to_le_bytes());
    bad_wire.extend_from_slice(&NodeId::new(1, 1).raw().to_le_bytes());
    bad_wire.extend_from_slice(&(NV_OVERRIDE_ALL_MASK + 1).to_le_bytes());
    assert!(matches!(
        decode_publish_overrides(&bad_wire),
        Err(CodecError::NonZeroReserved(_))
    ));

    encode_publish_overrides(
        &[opacity_only],
        &[(NodeId::new(1, 1), NV_SETTLED_VISUAL)],
        ResourceOverrideSlice::default(),
        &[],
        &mut buf,
    )
    .unwrap();
    let len = buf.len();
    buf[len - 4..].copy_from_slice(&(1u32 << 5).to_le_bytes());
    let (mut ov_cnt, mut st_cnt) = (0usize, 0usize);
    let err = decode_publish_overrides_with(&buf, |_| ov_cnt += 1, |_, _| st_cnt += 1, |_| {}, |_| {});
    assert!(matches!(err, Err(CodecError::NonZeroReserved(_))));
    assert_eq!((ov_cnt, st_cnt), (0, 0));

    let mut oom = Vec::new();
    oom.extend_from_slice(&u32::MAX.to_le_bytes());
    oom.extend_from_slice(&0u32.to_le_bytes());
    oom.extend_from_slice(&0u32.to_le_bytes());
    oom.extend_from_slice(&0u32.to_le_bytes());
    assert!(matches!(
        decode_publish_overrides(&oom),
        Err(CodecError::LenOverflow { .. } | CodecError::Truncated { .. })
    ));

    // A resource override carries 1..=NV_OVERRIDE_RES_MAX_WORDS words of a known field.
    let long: Vec<u32> = vec![0; NV_OVERRIDE_RES_MAX_WORDS as usize + 1];
    for (field, len) in [(NV_OVERRIDE_RES_FILTER, 0u32), (NV_OVERRIDE_RES_FILTER, NV_OVERRIDE_RES_MAX_WORDS + 1), (NV_OVERRIDE_RES_FIELDS, 1)] {
        let rec = [ResourceOverrideRecord { node: NodeId::new(1, 1), field, kind: 1, start: 0, len }];
        assert!(encode_publish_overrides(&[], &[], ResourceOverrideSlice { records: &rec, words: &long }, &[], &mut buf).is_err());
        assert!(buf.is_empty());
        let mut wire = Vec::new();
        wire.extend_from_slice(&0u32.to_le_bytes());
        wire.extend_from_slice(&0u32.to_le_bytes());
        wire.extend_from_slice(&1u32.to_le_bytes());
        wire.extend_from_slice(&0u32.to_le_bytes());
        wire.extend_from_slice(&NodeId::new(1, 1).raw().to_le_bytes());
        wire.extend_from_slice(&field.to_le_bytes());
        wire.extend_from_slice(&1u64.to_le_bytes());
        wire.extend_from_slice(&len.to_le_bytes());
        assert!(decode_publish_overrides(&wire).is_err());
    }
    // Out-of-range record slices are rejected, not read past the arena.
    let rec = [ResourceOverrideRecord { node: NodeId::new(1, 1), field: NV_OVERRIDE_RES_FILTER, kind: 1, start: 5, len: 4 }];
    assert!(encode_publish_overrides(&[], &[], ResourceOverrideSlice { records: &rec, words: &[1, 2, 3] }, &[], &mut buf).is_err());

    // Invalid param override kind rejected on encode and decode.
    let bad_param = NvParamOverride { kind: NV_PARAM_OVERRIDE_KIND_MAX + 1, ..NvParamOverride::f32(NodeId::new(1, 1), 1, 1.0) };
    assert!(matches!(
        encode_publish_overrides(&[], &[], ResourceOverrideSlice::default(), &[bad_param], &mut buf),
        Err(CodecError::BadEnum { ty: "NvParamOverrideKind", .. })
    ));

    // Pre-check rejects slices whose minimum encoded size exceeds MAX_HOST_RPC_PAYLOAD_BYTES
    // without attempting a huge allocation.
    let oversized_settled = vec![(NodeId::new(1, 1), NV_SETTLED_VISUAL); (4 * 1024 * 1024) / 8 + 1];
    assert!(matches!(
        encode_publish_overrides(&[], &oversized_settled, ResourceOverrideSlice::default(), &[], &mut buf),
        Err(CodecError::LenOverflow { .. })
    ));
    assert!(buf.is_empty());

    // Non-finite floats (NaN, +Inf, -Inf) rejected on decode with zero partial emission.
    for bad_float in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut wire = Vec::new();
        wire.extend_from_slice(&2u32.to_le_bytes()); // 2 overrides: first valid, second non-finite
        wire.extend_from_slice(&0u32.to_le_bytes());
        wire.extend_from_slice(&0u32.to_le_bytes());
        wire.extend_from_slice(&0u32.to_le_bytes());
        // Record 0: valid opacity
        wire.extend_from_slice(&NodeId::new(1, 1).raw().to_le_bytes());
        wire.extend_from_slice(&NV_OVERRIDE_OPACITY.to_le_bytes());
        wire.extend_from_slice(&0.5f32.to_le_bytes());
        // Record 1: non-finite translate_x
        wire.extend_from_slice(&NodeId::new(2, 1).raw().to_le_bytes());
        wire.extend_from_slice(&NV_OVERRIDE_TRANSLATE_X.to_le_bytes());
        wire.extend_from_slice(&bad_float.to_bits().to_le_bytes());

        let (mut ov_cnt, mut st_cnt) = (0usize, 0usize);
        let err = decode_publish_overrides_with(&wire, |_| ov_cnt += 1, |_, _| st_cnt += 1, |_| {}, |_| {});
        assert!(
            matches!(err, Err(CodecError::BadEnum { ty: "f32", .. })),
            "expected non-finite float rejection for {bad_float:?}, got {err:?}"
        );
        assert_eq!(
            (ov_cnt, st_cnt),
            (0, 0),
            "two-pass validator must emit zero records when any float is non-finite"
        );
    }
}
