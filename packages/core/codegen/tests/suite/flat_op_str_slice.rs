//! End-to-end codegen and 5-language runtime parity tests for `FlatOpFieldType::StrSlice`:
//! verifies C++20, Swift 6, Java 11, Dart 3, and TypeScript/Node decoders against identical
//! Rust-encoded wire buffers (`write_flat_op_str_bytes`) covering valid UTF-8/BOM/embedded-NUL/
//! boundaries and every rejection class (`SliceLenExceedsLimit`, `Truncated`, `NonZeroPadding`,
//! `InvalidUtf8`).

use crate::common;

use std::path::Path;

use nativeview_codec::{
    FlatOpDesc, FlatOpFieldDesc, FlatOpFieldType, FlatOpScopeDesc, FlatOpStreamDesc,
    FloatConstraint, write_flat_op_str_bytes,
};
use nativeview_codegen::{CodegenError, generate_flat_op_codec_files};

const TEXT_STREAM: FlatOpStreamDesc = FlatOpStreamDesc {
    name: "TextScene",
    kind_name: "nv.res.text_scene",
    max_ops_const_name: "MAX_TEXT_OPS",
    max_ops: 256,
    header: &[],
    scope: Some(FlatOpScopeDesc {
        limit_name: "MAX_TEXT_DEPTH",
        push_opcode: 5,
        pop_opcode: 6,
        max_depth: 2,
    }),
    ops: &[
        FlatOpDesc {
            name: "DrawText",
            opcode: 1,
            fields: &[
                FlatOpFieldDesc { name: "x", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc { name: "size", ty: FlatOpFieldType::F32(FloatConstraint::Positive) },
                FlatOpFieldDesc { name: "color", ty: FlatOpFieldType::ColorRgba },
                FlatOpFieldDesc { name: "text", ty: FlatOpFieldType::StrSlice { max_bytes: 64 } },
            ],
        },
        FlatOpDesc {
            name: "DualText",
            opcode: 2,
            fields: &[
                FlatOpFieldDesc { name: "font", ty: FlatOpFieldType::StrSlice { max_bytes: 16 } },
                FlatOpFieldDesc { name: "body", ty: FlatOpFieldType::StrSlice { max_bytes: 64 } },
                FlatOpFieldDesc { name: "weight", ty: FlatOpFieldType::U32 },
            ],
        },
        FlatOpDesc {
            name: "BareText",
            opcode: 3,
            fields: &[FlatOpFieldDesc { name: "text", ty: FlatOpFieldType::StrSlice { max_bytes: 32 } }],
        },
        FlatOpDesc {
            name: "LabeledPoly",
            opcode: 4,
            fields: &[
                FlatOpFieldDesc { name: "label", ty: FlatOpFieldType::StrSlice { max_bytes: 24 } },
                FlatOpFieldDesc { name: "width", ty: FlatOpFieldType::F32(FloatConstraint::NonNegative) },
                FlatOpFieldDesc {
                    name: "points",
                    ty: FlatOpFieldType::Point2Slice {
                        max_len: 16,
                        max_const_name: "MAX_TEXT_POINTS",
                        coord_constraint: FloatConstraint::Finite,
                    },
                },
            ],
        },
        FlatOpDesc {
            name: "PushGroup",
            opcode: 5,
            fields: &[FlatOpFieldDesc { name: "name", ty: FlatOpFieldType::StrSlice { max_bytes: 16 } }],
        },
        FlatOpDesc {
            name: "PopGroup",
            opcode: 6,
            fields: &[],
        },
    ],
};

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_bits().to_le_bytes());
}

fn build_valid_stream() -> Vec<u8> {
    let mut b = Vec::new();
    push_u32(&mut b, 8);
    // 1. DrawText: multi-byte UTF-8 (CJK + emoji)
    push_u32(&mut b, 1);
    push_f32(&mut b, 12.5);
    push_f32(&mut b, 16.0);
    push_u32(&mut b, 0xFF01_0203);
    assert!(write_flat_op_str_bytes(&mut b, "café 日本語 🚀", 64));
    // 2. DualText: exact max_bytes (16) + leading BOM + trailing scalar
    push_u32(&mut b, 2);
    assert!(write_flat_op_str_bytes(&mut b, "0123456789abcdef", 16));
    assert!(write_flat_op_str_bytes(&mut b, "\u{FEFF}bom", 64));
    push_u32(&mut b, 700);
    // 3. BareText: empty string ""
    push_u32(&mut b, 3);
    assert!(write_flat_op_str_bytes(&mut b, "", 32));
    // 4. LabeledPoly: 1-byte string (3 pad bytes) + width + 2 points
    push_u32(&mut b, 4);
    assert!(write_flat_op_str_bytes(&mut b, "A", 24));
    push_f32(&mut b, 2.0);
    push_u32(&mut b, 2);
    push_f32(&mut b, 1.0);
    push_f32(&mut b, 2.0);
    push_f32(&mut b, 3.0);
    push_f32(&mut b, 4.0);
    // 5-7. PushGroup x3 (depth cap 2 => 3rd overflows), then 1 PopGroup (eats overflow);
    // unwind emits 2 PopGroups.
    for name in ["g1", "g2", "g3"] {
        push_u32(&mut b, 5);
        assert!(write_flat_op_str_bytes(&mut b, name, 16));
    }
    push_u32(&mut b, 6);
    b
}

fn write_vectors(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create vectors dir");
    let valid = build_valid_stream();

    let mut embedded_nul = Vec::new();
    push_u32(&mut embedded_nul, 1);
    push_u32(&mut embedded_nul, 3);
    assert!(write_flat_op_str_bytes(&mut embedded_nul, "a\0b", 32));

    let mut over_max = Vec::new();
    push_u32(&mut over_max, 1);
    push_u32(&mut over_max, 3);
    assert!(write_flat_op_str_bytes(&mut over_max, &"a".repeat(33), 64));

    let mut u32_max = Vec::new();
    push_u32(&mut u32_max, 1);
    push_u32(&mut u32_max, 3);
    push_u32(&mut u32_max, u32::MAX);

    let mut trunc_str_len = Vec::new();
    push_u32(&mut trunc_str_len, 1);
    push_u32(&mut trunc_str_len, 3);

    let mut trunc_pad = Vec::new();
    push_u32(&mut trunc_pad, 1);
    push_u32(&mut trunc_pad, 3);
    push_u32(&mut trunc_pad, 5);
    trunc_pad.extend_from_slice(b"hell");

    let make_non_zero_pad = |len: u32, word: [u8; 4]| {
        let mut out = Vec::new();
        push_u32(&mut out, 1);
        push_u32(&mut out, 3);
        push_u32(&mut out, len);
        out.extend_from_slice(&word);
        out
    };

    let make_raw_bare = |raw: &[u8]| {
        let mut out = Vec::new();
        push_u32(&mut out, 1);
        push_u32(&mut out, 3);
        push_u32(&mut out, raw.len() as u32);
        out.extend_from_slice(raw);
        let pad = (4 - (raw.len() & 3)) & 3;
        out.extend(std::iter::repeat_n(0u8, pad));
        out
    };

    let mut trailing = Vec::new();
    push_u32(&mut trailing, 1);
    push_u32(&mut trailing, 3);
    assert!(write_flat_op_str_bytes(&mut trailing, "ok", 32));
    push_u32(&mut trailing, 0);

    for (name, data) in [
        ("valid.bin", valid),
        ("embedded_nul.bin", embedded_nul),
        ("over_max.bin", over_max),
        ("u32_max.bin", u32_max),
        ("trunc_str_len.bin", trunc_str_len),
        ("trunc_pad.bin", trunc_pad),
        ("non_zero_pad_rem1.bin", make_non_zero_pad(1, [b'a', 0, 1, 0])),
        ("non_zero_pad_rem2.bin", make_non_zero_pad(2, [b'a', b'b', 0, 1])),
        ("non_zero_pad_rem3.bin", make_non_zero_pad(3, [b'a', b'b', b'c', 1])),
        ("bad_utf8_overlong.bin", make_raw_bare(&[0xC0, 0xAF])),
        ("bad_utf8_overlong3.bin", make_raw_bare(&[0xE0, 0x80, 0xAF])),
        ("bad_utf8_overlong4.bin", make_raw_bare(&[0xF0, 0x80, 0x80, 0x80])),
        ("bad_utf8_surrogate.bin", make_raw_bare(&[0xED, 0xA0, 0x80])),
        ("bad_utf8_gt_10ffff.bin", make_raw_bare(&[0xF4, 0x90, 0x80, 0x80])),
        ("bad_utf8_trunc.bin", make_raw_bare(&[0xE2, 0x82])),
        ("trailing.bin", trailing),
    ] {
        std::fs::write(dir.join(name), data).expect("write vector");
    }
}

#[test]
fn str_slice_descriptor_validation_and_codegen_structure() {
    let first = generate_flat_op_codec_files(&TEXT_STREAM, common::FLAT_OP_MODULE).expect("generate text_scene codecs");
    let second = generate_flat_op_codec_files(&TEXT_STREAM, common::FLAT_OP_MODULE).expect("second deterministic pass");
    assert_eq!(first, second, "StrSlice flat-op codegen must be deterministic");
    assert_eq!(first.len(), 5);

    let [cxx, swift, java, dart, ts] = &first[..] else {
        unreachable!();
    };
    for f in &first {
        assert!(!f.content.contains('\r'), "{} contains CR", f.relative_path);
        assert!(f.content.ends_with('\n'), "{} missing trailing LF", f.relative_path);
        assert!(!f.content.contains(" \n"), "{} has trailing spaces", f.relative_path);
    }

    assert!(cxx.content.contains("#include <string_view>"));
    assert!(cxx.content.contains("#include <nv/generated/nv_wire_c11.generated.h>"));
    for (f, path) in first.iter().zip([
        "packages/modules/demo/cxx/include/nv/demo/nv_text_scene.generated.hpp",
        "packages/modules/demo/apple/Sources/NativeViewDemoApple/NvTextScene.generated.swift",
        "packages/modules/demo/android/src/main/java/io/github/nativeview/host/generated/NvTextScene.java",
        "packages/modules/demo/dart/lib/src/nv_text_scene.generated.dart",
        "packages/modules/demo/ts/nv_text_scene.generated.ts",
    ]) {
        assert_eq!(f.relative_path, path, "flat-op decoders land in the owning module's leaves");
    }
    assert!(cxx.content.contains("std::string_view text{};"));
    assert!(cxx.content.contains("nv_c11_utf8_valid("));
    assert!(cxx.content.contains("InvalidUtf8,"));
    assert!(cxx.content.contains("NonZeroPadding,"));

    assert!(swift.content.contains("case invalidUtf8"));
    assert!(swift.content.contains("case nonZeroPadding"));
    assert!(swift.content.contains("Utf8.isValid("));
    assert!(swift.content.contains("onDrawText(x: Float, size: Float, color: UInt32, text: String)"));
    assert!(swift.content.contains("onDualText(font: String, body: String, weight: UInt32)"));

    assert!(java.content.contains("import io.github.nativeview.host.Utf8;"));
    assert!(java.content.contains("INVALID_UTF8,"));
    assert!(java.content.contains("NON_ZERO_PADDING,"));
    assert!(java.content.contains("void onDualText(String font, String body, int weight);"));
    assert!(java.content.contains("void onLabeledPolyStart(int count, String label, float width);"));
    assert!(java.content.contains("ByteBuffer dup = null;"));
    assert!(java.content.contains("byte[] scratch = null;"));

    assert!(dart.content.contains("import 'package:nativeview_host/nativeview_host.dart' show Key64, decodeUtf8PreserveBom, isValidUtf8;"));
    assert!(dart.content.contains("invalidUtf8,"));
    assert!(dart.content.contains("nonZeroPadding,"));
    assert!(dart.content.contains("void onDualText(String font, String body, int weight);"));

    assert!(ts.content.contains("import { isValidUtf8, Key64, UTF8_DECODER } from '@nativeview/host';"));
    assert!(ts.content.contains("InvalidUtf8: 'invalid_utf8',"));
    assert!(ts.content.contains("NonZeroPadding: 'non_zero_padding',"));
    assert!(ts.content.contains("onDualText(font: string, body: string, weight: number): void;"));
    assert!(ts.content.contains("SharedArrayBuffer"));

    // Invalid StrSlice descriptors rejected up-front.
    let mut bad_zero = TEXT_STREAM;
    bad_zero.scope = None;
    bad_zero.ops = &[FlatOpDesc {
        name: "ZeroStr",
        opcode: 1,
        fields: &[FlatOpFieldDesc { name: "s", ty: FlatOpFieldType::StrSlice { max_bytes: 0 } }],
    }];
    assert!(matches!(
        generate_flat_op_codec_files(&bad_zero, common::FLAT_OP_MODULE),
        Err(CodegenError::Validation(ref m)) if m.contains("max_bytes")
    ));

    let mut bad_huge = bad_zero;
    bad_huge.ops = &[FlatOpDesc {
        name: "HugeStr",
        opcode: 1,
        fields: &[FlatOpFieldDesc {
            name: "s",
            ty: FlatOpFieldType::StrSlice { max_bytes: 0x1000_0000 },
        }],
    }];
    assert!(matches!(
        generate_flat_op_codec_files(&bad_huge, common::FLAT_OP_MODULE),
        Err(CodegenError::Validation(ref m)) if m.contains("max_bytes")
    ));

    let mut bad_header = TEXT_STREAM;
    bad_header.header = &[FlatOpFieldDesc {
        name: "title",
        ty: FlatOpFieldType::StrSlice { max_bytes: 64 },
    }];
    assert!(generate_flat_op_codec_files(&bad_header, common::FLAT_OP_MODULE).is_err());

    let mut bad_pop = TEXT_STREAM;
    bad_pop.scope = Some(FlatOpScopeDesc {
        limit_name: "MAX_TEXT_DEPTH",
        push_opcode: 5,
        pop_opcode: 3,
        max_depth: 2,
    });
    assert!(generate_flat_op_codec_files(&bad_pop, common::FLAT_OP_MODULE).is_err());

    // Field named `count` on an op with Point2Slice must be rejected (collides with Start `count`).
    let mut bad_count = bad_zero;
    bad_count.ops = &[FlatOpDesc {
        name: "BadPoly",
        opcode: 1,
        fields: &[
            FlatOpFieldDesc { name: "count", ty: FlatOpFieldType::U32 },
            FlatOpFieldDesc {
                name: "points",
                ty: FlatOpFieldType::Point2Slice {
                    max_len: 16,
                    max_const_name: "MAX_BAD_POINTS",
                    coord_constraint: FloatConstraint::Finite,
                },
            },
        ],
    }];
    assert!(matches!(
        generate_flat_op_codec_files(&bad_count, common::FLAT_OP_MODULE),
        Err(CodegenError::Validation(ref m)) if m.contains("`count`")
    ));
}

#[test]
fn str_slice_runtime_parity_across_all_five_host_languages() {
    let files = generate_flat_op_codec_files(&TEXT_STREAM, common::FLAT_OP_MODULE).expect("generate");
    let [cxx, swift, java, dart, ts] = &files[..] else {
        unreachable!();
    };
    let dir = std::env::temp_dir().join(format!("nv_flat_op_str_e2e_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let vec_dir = dir.join("vectors");
    write_vectors(&vec_dir);

    common::flat_op_str_drivers::run_cxx_driver(&dir, &vec_dir, &cxx.content);
    common::flat_op_str_drivers::run_swift_driver(&dir, &vec_dir, &swift.content);
    common::flat_op_str_drivers::run_java_driver(&dir, &vec_dir, &java.content);
    common::flat_op_str_drivers::run_dart_driver(&dir, &vec_dir, &dart.content);
    common::flat_op_str_drivers::run_ts_driver(&dir, &vec_dir, &ts.content);

    let _ = std::fs::remove_dir_all(&dir);
}
