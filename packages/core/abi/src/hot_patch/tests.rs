use nativeview_codec::{CodecError, DEFAULT_MAX_BYTES};

use super::*;

#[test]
fn hot_patch_roundtrips_all_variants_and_rejects_corrupt_inputs() {
    let cases = vec![
        (
            1u8,
            HotPatchMsg::SourceEdits {
                generation: 101,
                edits: vec![1, 0, 255],
            },
        ),
        (
            1u8,
            HotPatchMsg::SourceEdits {
                generation: 0,
                edits: vec![],
            },
        ),
        (
            2u8,
            HotPatchMsg::DylibReload {
                generation: 99,
                base_generation: 98,
                dylib_path: "target/debug/libnativeview_studio_workspace.dylib".into(),
                build_ms: 287,
                place_remap: vec![1, 2, 3],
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
    bad_bool.push(4);
    bad_bool.extend_from_slice(&1u64.to_le_bytes()); // generation
    bad_bool.push(7);
    assert_eq!(
        HotPatchMsg::from_bytes(&bad_bool),
        Err(HotPatchDecodeError::InvalidBool(7))
    );

    let oversized = HotPatchMsg::SourceEdits {
        generation: 1,
        edits: vec![0; DEFAULT_MAX_BYTES + 1],
    };
    assert_eq!(
        oversized.to_bytes(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES
        })
    );
}

#[test]
fn protocol_descriptor_matches_all_variants() {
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
            (1, "SourceEdits"),
            (2, "DylibReload"),
            (3, "DevStatus"),
            (4, "ReloadAck"),
            (5, "ClientHello"),
            (6, "DebugRequest"),
            (7, "DebugResponse"),
        ]
    );
}

#[test]
fn hosts_learn_what_goes_to_the_app_and_what_is_acknowledged() {
    let edits = HotPatchMsg::SourceEdits {
        generation: 3,
        edits: Vec::new(),
    };
    assert_eq!(
        (edits.is_for_app(), edits.generation_to_acknowledge()),
        (true, Some(3))
    );
    assert_eq!(edits.outcome(true), Ok(true));
    assert!(edits.outcome(false).is_err());
    let reload = HotPatchMsg::DylibReload {
        generation: 4,
        base_generation: 3,
        dylib_path: String::new(),
        build_ms: 0,
        place_remap: Vec::new(),
    };
    assert_eq!(
        (reload.is_for_app(), reload.generation_to_acknowledge()),
        (false, Some(4))
    );
    assert_eq!(reload.outcome(false), Ok(false));
    let status = HotPatchMsg::DevStatus {
        message: String::new(),
        latency_ms: 0,
    };
    assert_eq!(
        (status.is_for_app(), status.generation_to_acknowledge()),
        (false, None)
    );
}

#[test]
fn place_remap_roundtrips_maps_lines_cols_and_handles_windows_slashes() {
    use nativeview_codec::{NvDecode, NvEncode};

    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: "examples/counter/src/main.rs".into(),
            hunks: vec![
                PlaceHunk {
                    new_start_line: 1,
                    new_start_col: 1,
                    new_end_line: 13,
                    new_end_col: 1,
                    old_start_line: 1,
                    old_start_col: 1,
                    old_end_line: 1,
                    old_end_col: 1,
                },
                PlaceHunk {
                    new_start_line: 20,
                    new_start_col: 10,
                    new_end_line: 20,
                    new_end_col: 18,
                    old_start_line: 8,
                    old_start_col: 10,
                    old_end_line: 8,
                    old_end_col: 12,
                },
            ],
            moves: Vec::new(),
            ambiguous: false,
        }],
    };
    let bytes = remap.encode_to_vec().unwrap();
    let decoded = PlaceRemap::decode_exact(&bytes).unwrap();
    assert_eq!(decoded, remap);

    assert_eq!(
        decoded.map_to_old("examples/counter/src/main.rs", 5, 1),
        RemappedPlace::Replaced
    );
    assert_eq!(
        decoded.map_to_old("examples/counter/src/main.rs", 15, 9),
        RemappedPlace::Moved(3, 9)
    );
    assert_eq!(
        decoded.map_to_old(r"examples\counter\src\main.rs", 20, 22),
        RemappedPlace::Moved(8, 16)
    );
    assert_eq!(
        decoded.map_to_old("examples/counter/src/main.rs", 20, 12),
        RemappedPlace::Replaced
    );
    assert_eq!(
        decoded.map_to_old("examples/counter/src/other.rs", 15, 9),
        RemappedPlace::Unchanged
    );

    // Non-NVSS payloads return None cleanly so callers fall back without corruption.
    assert_eq!(attach_place_remap(b"v1:42", &bytes), None);
    assert_eq!(attach_place_remap(&[], &bytes), None);
}

#[test]
fn place_move_roundtrips_wins_over_overlapping_hunk_and_handles_is_empty() {
    use nativeview_codec::{NvDecode, NvEncode};

    // A PlaceRemap containing ONLY moves (zero hunks) is NOT empty.
    let moves_only = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: "src/app.rs".into(),
            hunks: Vec::new(),
            moves: vec![PlaceMove {
                new_line: 12,
                new_col_from: 9,
                new_col_to: 40,
                old_line: 4,
                col_delta: 4,
            }],
            ambiguous: false,
        }],
    };
    assert!(!moves_only.is_empty());
    let encoded = moves_only.encode_to_vec().unwrap();
    assert_eq!(PlaceRemap::decode_exact(&encoded).unwrap(), moves_only);
    assert_eq!(
        moves_only.map_to_old("src/app.rs", 12, 13),
        RemappedPlace::Moved(4, 9)
    );

    // Empty file entry (no hunks, no moves, not ambiguous) counts as empty.
    assert!(
        PlaceRemap {
            files: vec![FilePlaceRemap {
                file: "src/app.rs".into(),
                hunks: Vec::new(),
                moves: Vec::new(),
                ambiguous: false,
            }],
        }
        .is_empty()
    );

    // Overlapping hunk (would return Replaced) vs move (MUST win!), plus different first-line vs
    // body-line col_delta, zero-delta raw string line, and invalid col_delta underflow -> Replaced.
    let entry = FilePlaceRemap {
        file: "src/app.rs".into(),
        hunks: vec![PlaceHunk {
            new_start_line: 10,
            new_start_col: 1,
            new_end_line: 20,
            new_end_col: 1,
            old_start_line: 10,
            old_start_col: 1,
            old_end_line: 20,
            old_end_col: 1,
        }],
        moves: vec![
            // First line moved onto a wrapper line (+12 cols).
            PlaceMove {
                new_line: 11,
                new_col_from: 17,
                new_col_to: 50,
                old_line: 5,
                col_delta: 12,
            },
            // Body line indented (+4 cols).
            PlaceMove {
                new_line: 12,
                new_col_from: 9,
                new_col_to: 40,
                old_line: 6,
                col_delta: 4,
            },
            // Non-reindented raw string continuation line (col_delta == 0).
            PlaceMove {
                new_line: 13,
                new_col_from: 1,
                new_col_to: 30,
                old_line: 7,
                col_delta: 0,
            },
            // Bad delta producing old_col <= 0 must fall back safely to Replaced.
            PlaceMove {
                new_line: 14,
                new_col_from: 2,
                new_col_to: 10,
                old_line: 8,
                col_delta: 5,
            },
        ],
        ambiguous: false,
    };

    // Inside hunk AND inside moves -> moves win!
    assert_eq!(entry.map_to_old(11, 20), RemappedPlace::Moved(5, 8));
    assert_eq!(entry.map_to_old(12, 13), RemappedPlace::Moved(6, 9));
    assert_eq!(entry.map_to_old(13, 1), RemappedPlace::Moved(7, 1));
    assert_eq!(entry.map_to_old(14, 3), RemappedPlace::Replaced);
    // Inside hunk but outside any move -> Replaced.
    assert_eq!(entry.map_to_old(11, 5), RemappedPlace::Replaced);
    assert_eq!(entry.map_to_old(15, 5), RemappedPlace::Replaced);

    let full = PlaceRemap { files: vec![entry] };
    let bytes = full.encode_to_vec().unwrap();
    assert_eq!(PlaceRemap::decode_exact(&bytes).unwrap(), full);
}
