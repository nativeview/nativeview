//! `FloatConstraint::Positive` in generated flat-op readers: every language rejects `<= 0` (both
//! zeros included) with `NonPositiveFloat`, in headers, op fields, and slice coordinates, and emits
//! no `NegativeFloat` check for it.

mod common;

use nativeview_codec::{FlatOpDesc, FlatOpFieldDesc, FlatOpFieldType, FlatOpStreamDesc, FloatConstraint};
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
