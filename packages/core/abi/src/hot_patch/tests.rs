use nativeview_codec::{CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};

use super::*;

#[test]
fn hot_patch_v2_roundtrips_all_variants_and_rejects_corrupt_inputs() {
    let key = 0x5EED_0000_0000_0002_u64;
    let cases = vec![
        (
            1u8,
            HotPatchMsg::TemplatePatch {
                generation: 42,
                template_key: key,
                node_path: vec![0, 2, 1],
                target_test_id: Some("studio-panel".into()),
                row_patch_words: vec![1, 0x1122_3344, 0x5566_7788, 1, 0, u32::MAX, 0x3F80_0000],
                text_updates: vec![(0, "AETHER".into()), (3, "東京テスト".into())],
                text_replacements: vec![("Old".into(), "New".into())],
            },
        ),
        (
            1u8,
            HotPatchMsg::TemplatePatch {
                generation: 1,
                template_key: 0,
                node_path: vec![],
                target_test_id: None,
                row_patch_words: vec![],
                text_updates: vec![],
                text_replacements: vec![],
            },
        ),
        (
            2u8,
            HotPatchMsg::DylibReload {
                generation: 99,
                dylib_path: "target/debug/libnativeview_studio_workspace.dylib".into(),
                build_ms: 287,
            },
        ),
        (
            3u8,
            HotPatchMsg::DevStatus {
                message: "watching 4 crates".into(),
                latency_ms: 8,
            },
        ),
        (
            4u8,
            HotPatchMsg::ReloadAck {
                generation: 99,
                ok: true,
                applied: true,
                applied_ms: 14,
                detail: String::new(),
            },
        ),
        (
            4u8,
            HotPatchMsg::ReloadAck {
                generation: 100,
                ok: false,
                applied: false,
                applied_ms: 3,
                detail: "dlopen failed".into(),
            },
        ),
        (
            5u8,
            HotPatchMsg::ClientHello {
                client_kind: "web".into(),
                bundle_hash: "a1b2c3d4e5f60718".into(),
                reloaded_generation: 99,
            },
        ),
        (
            6u8,
            HotPatchMsg::DebugRequest {
                req_id: 7,
                payload: vec![1, 2, 3, 4],
            },
        ),
        (
            6u8,
            HotPatchMsg::DebugRequest {
                req_id: 0,
                payload: vec![],
            },
        ),
        (
            7u8,
            HotPatchMsg::DebugResponse {
                req_id: 7,
                payload: vec![9, 8, 7],
            },
        ),
        (
            7u8,
            HotPatchMsg::DebugResponse {
                req_id: u64::MAX,
                payload: vec![],
            },
        ),
    ];

    for (expected_tag, msg) in &cases {
        assert_eq!(msg.variant_tag(), *expected_tag);
        let bin = msg.to_bytes().unwrap();
        assert!(bin.starts_with(&HOT_PATCH_WIRE_MAGIC));
        assert_eq!(bin[HOT_PATCH_WIRE_MAGIC.len()], HOT_PATCH_VERSION);
        assert_eq!(bin[HOT_PATCH_WIRE_MAGIC.len() + 1], *expected_tag);
        assert_eq!(HotPatchMsg::from_bytes(&bin).unwrap(), *msg);
        for cut in 0..bin.len() {
            assert_eq!(
                HotPatchMsg::from_bytes(&bin[..cut]),
                Err(HotPatchDecodeError::Truncated)
            );
        }
        let mut extended = bin.clone();
        extended.push(0xAA);
        assert_eq!(
            HotPatchMsg::from_bytes(&extended),
            Err(HotPatchDecodeError::TrailingBytes(1))
        );
    }

    assert_eq!(
        HotPatchMsg::from_bytes(b"WRONG_MAGIC_1234\x02\x01"),
        Err(HotPatchDecodeError::InvalidMagic)
    );
    let mut bad_ver = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_ver.extend_from_slice(&[1, 1]);
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_ver),
        Err(HotPatchDecodeError::UnsupportedVersion(1))
    );
    let mut bad_var = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_var.extend_from_slice(&[HOT_PATCH_VERSION, 0xFF]);
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_var),
        Err(HotPatchDecodeError::UnknownVariant(0xFF))
    );
    let mut bad_oom = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_oom.push(HOT_PATCH_VERSION);
    bad_oom.push(1);
    bad_oom.extend_from_slice(&1u64.to_le_bytes()); // generation
    bad_oom.extend_from_slice(&0u64.to_le_bytes()); // template_key
    bad_oom.extend_from_slice(&(u32::MAX).to_le_bytes()); // node_path len
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_oom),
        Err(HotPatchDecodeError::LimitExceeded)
    );
    let mut bad_dbg_oom = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_dbg_oom.push(HOT_PATCH_VERSION);
    bad_dbg_oom.push(6);
    bad_dbg_oom.extend_from_slice(&1u64.to_le_bytes()); // req_id
    bad_dbg_oom.extend_from_slice(&((DEFAULT_MAX_BYTES as u32) + 1).to_le_bytes());
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_dbg_oom),
        Err(HotPatchDecodeError::LimitExceeded)
    );
    assert_eq!(
        HotPatchMsg::from_bytes(br#"{"type":"dev_status","message":"x","latency_ms":0}"#),
        Err(HotPatchDecodeError::InvalidMagic)
    );
    let mut bad_utf8 = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_utf8.push(HOT_PATCH_VERSION);
    bad_utf8.push(3);
    bad_utf8.extend_from_slice(&2u32.to_le_bytes());
    bad_utf8.extend_from_slice(&[0xFF, 0xFE]);
    bad_utf8.extend_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_utf8),
        Err(HotPatchDecodeError::InvalidUtf8)
    );
    let mut bad_bool = Vec::from(HOT_PATCH_WIRE_MAGIC);
    bad_bool.push(HOT_PATCH_VERSION);
    bad_bool.push(1);
    bad_bool.extend_from_slice(&1u64.to_le_bytes());
    bad_bool.extend_from_slice(&0u64.to_le_bytes());
    bad_bool.extend_from_slice(&0u32.to_le_bytes());
    bad_bool.push(7);
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_bool),
        Err(HotPatchDecodeError::InvalidBool(7))
    );

    let oversized = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: 0,
        node_path: vec![0; DEFAULT_MAX_ITEMS + 1],
        target_test_id: None,
        row_patch_words: vec![],
        text_updates: vec![],
        text_replacements: vec![],
    };
    assert_eq!(
        oversized.to_bytes(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_ITEMS + 1,
            max: DEFAULT_MAX_ITEMS,
        })
    );
}

#[test]
fn protocol_descriptor_matches_all_seven_variants() {
    assert_eq!(HOT_PATCH_PROTOCOL_DESC.name, "HotPatch");
    assert_eq!(HOT_PATCH_PROTOCOL_DESC.magic, &HOT_PATCH_WIRE_MAGIC);
    assert_eq!(HOT_PATCH_PROTOCOL_DESC.version, HOT_PATCH_VERSION);
    let tags: Vec<(u8, &str)> = HOT_PATCH_PROTOCOL_DESC
        .variants
        .iter()
        .map(|v| (v.tag, v.name))
        .collect();
    assert_eq!(
        tags,
        vec![
            (1, "TemplatePatch"),
            (2, "DylibReload"),
            (3, "DevStatus"),
            (4, "ReloadAck"),
            (5, "ClientHello"),
            (6, "DebugRequest"),
            (7, "DebugResponse"),
        ]
    );
}
