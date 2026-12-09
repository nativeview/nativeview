//! `FloatConstraint::Positive` in generated flat-op readers: every language rejects `<= 0` (both
//! zeros included) with `NonPositiveFloat`, in headers, op fields, and slice coordinates, and emits
//! no `NegativeFloat` check for it.

use crate::common;

use nativeview_codec::{
    FlatOpDesc, FlatOpFieldDesc, FlatOpFieldType, FlatOpFlagBitDesc, FlatOpStreamDesc,
    FloatConstraint,
};
use nativeview_codegen::generate_flat_op_codec_files;

const POSITIVE: FlatOpFieldType = FlatOpFieldType::F32(FloatConstraint::Positive);

const STREAM: FlatOpStreamDesc = FlatOpStreamDesc {
    name: "PosStream",
    kind_name: "nv.res.pos_stream",
    max_ops_const_name: "MAX_POS_OPS",
    max_ops: 1024,
    header: &[FlatOpFieldDesc { name: "extent", ty: POSITIVE }],
    scope: None,
    ops: &[
        FlatOpDesc { name: "Scale", opcode: 1, fields: &[FlatOpFieldDesc { name: "scale", ty: POSITIVE }] },
        FlatOpDesc {
            name: "Dots",
            opcode: 2,
            fields: &[FlatOpFieldDesc {
                name: "points",
                ty: FlatOpFieldType::Point2Slice {
                    max_len: 64,
                    max_const_name: "MAX_POS_POINTS",
                    coord_constraint: FloatConstraint::Positive,
                },
            }],
        },
    ],
};

#[test]
fn positive_fields_reject_zero_and_negative_in_every_language() {
    let files = generate_flat_op_codec_files(&STREAM, common::FLAT_OP_MODULE).expect("generate");
    let all: String = files.iter().map(|f| f.content.as_str()).collect::<Vec<_>>().join("\n");
    for needle in [
        // C++
        "NonPositiveFloat,",
        "if (out_header.extent <= 0.0f) {\n    return Error::NonPositiveFloat;",
        "if (v <= 0.0f) {\n            return DecodeResult{Error::NonPositiveFloat",
        "if (px <= 0.0f || py <= 0.0f) {\n            return DecodeResult{Error::NonPositiveFloat",
        // Swift
        "case nonPositiveFloat",
        "guard v > 0 else { return .nonPositiveFloat }",
        "guard px > 0, py > 0 else { return .nonPositiveFloat }",
        // Java
        "NON_POSITIVE_FLOAT,",
        "if (_h_extent <= 0.0f) return Error.NON_POSITIVE_FLOAT;",
        "if (_f_scale <= 0.0f) return Error.NON_POSITIVE_FLOAT;",
        "if (px <= 0.0f || py <= 0.0f) return Error.NON_POSITIVE_FLOAT;",
        // Dart
        "nonPositiveFloat,",
        "if (v <= 0.0) {\n        return NvPosStreamError.nonPositiveFloat;",
        "if (px <= 0.0 || py <= 0.0) {\n              return NvPosStreamError.nonPositiveFloat;",
        // TypeScript
        "NonPositiveFloat: 'non_positive_float',",
        "if (v <= 0) {\n      return NvPosStreamError.NonPositiveFloat;",
        "if (_f_scale <= 0) {\n          return NvPosStreamError.NonPositiveFloat;",
        "if (px <= 0 || py <= 0) {\n            return NvPosStreamError.NonPositiveFloat;",
    ] {
        assert!(all.contains(needle), "generated readers lack `{needle}`");
    }
    for absent in ["return Error::NegativeFloat", "return .negativeFloat", "return Error.NEGATIVE_FLOAT", "Error.negativeFloat;", "Error.NegativeFloat;"] {
        assert!(!all.contains(absent), "a Positive-only stream must not check `{absent}`");
    }
}

#[test]
fn bit_flags_emit_constants_validation_seen_flags_and_tinted_color_across_all_5_languages() {
    const FILL: u32 = 1 << 0;
    const BITS: &[FlatOpFlagBitDesc] = &[
        FlatOpFlagBitDesc::new("PAINT_FILL", 0).zero_when_clear("fill", 0xFFFF_FFFF),
        FlatOpFlagBitDesc::new("PAINT_FILL_CURRENT_COLOR", 1)
            .requires(FILL)
            .zero_when_set("fill", 0x00FF_FFFF),
    ];
    const FLAG_STREAM: FlatOpStreamDesc = FlatOpStreamDesc {
        name: "FlagStream",
        kind_name: "nv.res.flag_stream",
        max_ops_const_name: "MAX_FLAG_OPS",
        max_ops: 64,
        header: &[],
        scope: None,
        ops: &[FlatOpDesc {
            name: "Paint",
            opcode: 1,
            fields: &[
                FlatOpFieldDesc {
                    name: "flags",
                    ty: FlatOpFieldType::BitFlags {
                        all_const_name: Some("ALL_PAINT_FLAGS"),
                        bits: BITS,
                    },
                },
                FlatOpFieldDesc {
                    name: "fill",
                    ty: FlatOpFieldType::ColorRgba,
                },
            ],
        }],
    };
    let files = generate_flat_op_codec_files(&FLAG_STREAM, common::FLAT_OP_MODULE).expect("generate");
    assert_eq!(files.len(), 5);
    for f in &files {
        assert!(!f.content.contains('\r'), "{} contains CR", f.relative_path);
        assert!(f.content.ends_with('\n'), "{} missing trailing LF", f.relative_path);
        assert!(!f.content.contains(" \n"), "{} has trailing spaces", f.relative_path);
    }
    let all: String = files.iter().map(|f| f.content.as_str()).collect::<Vec<_>>().join("\n");
    for needle in [
        // C++
        "inline constexpr uint32_t kPaintFill = 1u << 0u;",
        "inline constexpr uint32_t kAllPaintFlags = 0x3u;",
        "resolve_tinted_color(",
        "uint32_t seen_flags{0};",
        "Error::InvalidFlags",
        // Swift
        "public static let paintFill: UInt32 = 1 << 0",
        "public static let allPaintFlags: UInt32 = 0x3",
        "public static func resolveTintedColor(",
        "seenFlags: inout UInt32",
        "case invalidFlags",
        // Java
        "public static final int PAINT_FILL = 1 << 0;",
        "public static final int ALL_PAINT_FLAGS = 0x3;",
        "public static int resolveTintedColor(",
        "int[] outSeenFlags",
        "INVALID_FLAGS,",
        // Dart
        "static const int paintFill = 1 << 0;",
        "static const int allPaintFlags = 0x3;",
        "static int resolveTintedColor(",
        "validateWithFlags(",
        "invalidFlags,",
        // TypeScript
        "export const NV_FLAG_STREAM_PAINT_FILL = 0x1;",
        "export const NV_FLAG_STREAM_ALL_PAINT_FLAGS = 0x3;",
        "export function resolveFlagStreamTintedColor(",
        "validateFlagStreamWithFlags(",
        "InvalidFlags: 'invalid_flags',",
    ] {
        assert!(all.contains(needle), "generated bit-flag decoders lack `{needle}`");
    }

    // Invalid BitFlags specs must be rejected at codegen time.
    let mut bad_requires = FLAG_STREAM;
    const SELF_REQ: &[FlatOpFlagBitDesc] = &[FlatOpFlagBitDesc::new("BAD", 0).requires(1)];
    bad_requires.ops = &[FlatOpDesc {
        name: "Bad",
        opcode: 1,
        fields: &[FlatOpFieldDesc {
            name: "flags",
            ty: FlatOpFieldType::BitFlags { all_const_name: None, bits: SELF_REQ },
        }],
    }];
    assert!(generate_flat_op_codec_files(&bad_requires, common::FLAT_OP_MODULE).is_err());

    let mut bad_target = FLAG_STREAM;
    const UNKNOWN_FIELD: &[FlatOpFlagBitDesc] =
        &[FlatOpFlagBitDesc::new("BAD", 0).zero_when_clear("missing", 0xFF)];
    bad_target.ops = &[FlatOpDesc {
        name: "Bad",
        opcode: 1,
        fields: &[FlatOpFieldDesc {
            name: "flags",
            ty: FlatOpFieldType::BitFlags { all_const_name: None, bits: UNKNOWN_FIELD },
        }],
    }];
    assert!(generate_flat_op_codec_files(&bad_target, common::FLAT_OP_MODULE).is_err());
}
