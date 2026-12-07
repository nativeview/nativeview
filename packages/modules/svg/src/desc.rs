//! Canonical `nativeview-codec` schema descriptor ([`SVG_PICTURE_CODEC_DESC`]) for flat
//! `nv.res.svg_picture` streams: `nativeview-cli codegen abi` renders it into the zero-allocation C++,
//! Swift, Java, Dart, and TypeScript readers every native host draws `nv.svg` with.

use nativeview_codec::{
    FlatOpDesc, FlatOpFieldDesc, FlatOpFieldType, FlatOpFlagBitDesc, FlatOpStreamDesc,
    FloatConstraint,
};

use crate::MAX_SVG_OPS;

pub(crate) const OP_MOVE_TO: u32 = 1;
pub(crate) const OP_LINE_TO: u32 = 2;
pub(crate) const OP_QUAD_TO: u32 = 3;
pub(crate) const OP_CUBIC_TO: u32 = 4;
pub(crate) const OP_CLOSE: u32 = 5;
pub(crate) const OP_PAINT_PATH: u32 = 6;

/// `PaintPath.flags`: fill the accumulated path with `fill`.
pub const PAINT_FILL: u32 = 1 << 0;
/// `PaintPath.flags`: stroke the accumulated path with `stroke` at `stroke_width`.
pub const PAINT_STROKE: u32 = 1 << 1;
/// `PaintPath.flags`: fill with the even-odd rule (non-zero otherwise).
pub const PAINT_EVEN_ODD: u32 = 1 << 2;
/// `PaintPath.flags`: the fill is `currentColor` (requires [`PAINT_FILL`]); `fill` then holds its
/// untinted color, opaque black at the paint's opacity (`rgb == 0`), and a node tint paints
/// `tint.rgb` at `(tint.a * fill.a + 127) / 255`.
pub const PAINT_FILL_CURRENT_COLOR: u32 = 1 << 3;
/// `PaintPath.flags`: the stroke is `currentColor` (requires [`PAINT_STROKE`]); as
/// [`PAINT_FILL_CURRENT_COLOR`] for `stroke`.
pub const PAINT_STROKE_CURRENT_COLOR: u32 = 1 << 4;
/// `PaintPath.flags`: butt stroke cap (requires [`PAINT_STROKE`], mutually exclusive with
/// [`PAINT_STROKE_CAP_SQUARE`]; when neither cap bit is set, the stroke uses round caps).
pub const PAINT_STROKE_CAP_BUTT: u32 = 1 << 5;
/// `PaintPath.flags`: square stroke cap (requires [`PAINT_STROKE`], mutually exclusive with
/// [`PAINT_STROKE_CAP_BUTT`]).
pub const PAINT_STROKE_CAP_SQUARE: u32 = 1 << 6;
/// `PaintPath.flags`: miter stroke join (requires [`PAINT_STROKE`], mutually exclusive with
/// [`PAINT_STROKE_JOIN_BEVEL`]; when neither join bit is set, the stroke uses round joins).
pub const PAINT_STROKE_JOIN_MITER: u32 = 1 << 7;
/// `PaintPath.flags`: bevel stroke join (requires [`PAINT_STROKE`], mutually exclusive with
/// [`PAINT_STROKE_JOIN_MITER`]).
pub const PAINT_STROKE_JOIN_BEVEL: u32 = 1 << 8;

/// Single-source bitflag specification for `PaintPath.flags`, consumed by both Rust validation
/// and `cargo xtask codegen abi` (C++, Swift, Java, Dart, TypeScript).
pub const PAINT_FLAG_BITS: &[FlatOpFlagBitDesc] = &[
    FlatOpFlagBitDesc::new("PAINT_FILL", 0).zero_when_clear("fill", 0xFFFF_FFFF),
    FlatOpFlagBitDesc::new("PAINT_STROKE", 1).zero_when_clear("stroke", 0xFFFF_FFFF),
    FlatOpFlagBitDesc::new("PAINT_EVEN_ODD", 2),
    FlatOpFlagBitDesc::new("PAINT_FILL_CURRENT_COLOR", 3)
        .requires(PAINT_FILL)
        .zero_when_set("fill", 0x00FF_FFFF),
    FlatOpFlagBitDesc::new("PAINT_STROKE_CURRENT_COLOR", 4)
        .requires(PAINT_STROKE)
        .zero_when_set("stroke", 0x00FF_FFFF),
    FlatOpFlagBitDesc::new("PAINT_STROKE_CAP_BUTT", 5).requires(PAINT_STROKE),
    FlatOpFlagBitDesc::new("PAINT_STROKE_CAP_SQUARE", 6).requires(PAINT_STROKE),
    FlatOpFlagBitDesc::new("PAINT_STROKE_JOIN_MITER", 7).requires(PAINT_STROKE),
    FlatOpFlagBitDesc::new("PAINT_STROKE_JOIN_BEVEL", 8).requires(PAINT_STROKE),
];

const fn coord(name: &'static str) -> FlatOpFieldDesc {
    FlatOpFieldDesc {
        name,
        ty: FlatOpFieldType::F32(FloatConstraint::Finite),
    }
}

/// Canonical descriptor for `nv.res.svg_picture`.
///
/// The header carries the picture identity (`content_hash`, XXH64 over every word after it) and
/// its `viewBox`. Path commands accumulate one path; `PaintPath` paints it (fill and/or stroke per
/// `flags`) and starts the next one. Only `currentColor` paints take a node tint; fixed colors
/// never change. Every native host replays this stream onto its own vector
/// path API (CoreGraphics, SwiftUI, android.graphics, Compose, dart:ui, cairo, Qt, Direct2D).
pub const SVG_PICTURE_CODEC_DESC: FlatOpStreamDesc = FlatOpStreamDesc {
    name: "SvgPicture",
    kind_name: "nv.res.svg_picture",
    max_ops_const_name: "MAX_SVG_OPS",
    max_ops: MAX_SVG_OPS as u32,
    header: &[
        FlatOpFieldDesc {
            name: "content_hash_lo",
            ty: FlatOpFieldType::U32,
        },
        FlatOpFieldDesc {
            name: "content_hash_hi",
            ty: FlatOpFieldType::U32,
        },
        coord("view_box_x"),
        coord("view_box_y"),
        FlatOpFieldDesc {
            name: "view_box_width",
            ty: FlatOpFieldType::F32(FloatConstraint::Positive),
        },
        FlatOpFieldDesc {
            name: "view_box_height",
            ty: FlatOpFieldType::F32(FloatConstraint::Positive),
        },
    ],
    scope: None,
    ops: &[
        FlatOpDesc {
            name: "MoveTo",
            opcode: OP_MOVE_TO,
            fields: &[coord("x"), coord("y")],
        },
        FlatOpDesc {
            name: "LineTo",
            opcode: OP_LINE_TO,
            fields: &[coord("x"), coord("y")],
        },
        FlatOpDesc {
            name: "QuadTo",
            opcode: OP_QUAD_TO,
            fields: &[coord("cx"), coord("cy"), coord("x"), coord("y")],
        },
        FlatOpDesc {
            name: "CubicTo",
            opcode: OP_CUBIC_TO,
            fields: &[
                coord("c1x"),
                coord("c1y"),
                coord("c2x"),
                coord("c2y"),
                coord("x"),
                coord("y"),
            ],
        },
        FlatOpDesc {
            name: "Close",
            opcode: OP_CLOSE,
            fields: &[],
        },
        FlatOpDesc {
            name: "PaintPath",
            opcode: OP_PAINT_PATH,
            fields: &[
                FlatOpFieldDesc {
                    name: "flags",
                    ty: FlatOpFieldType::BitFlags {
                        all_const_name: Some("ALL_PAINT_FLAGS"),
                        bits: PAINT_FLAG_BITS,
                    },
                },
                FlatOpFieldDesc {
                    name: "fill",
                    ty: FlatOpFieldType::ColorRgba,
                },
                FlatOpFieldDesc {
                    name: "stroke",
                    ty: FlatOpFieldType::ColorRgba,
                },
                FlatOpFieldDesc {
                    name: "stroke_width",
                    ty: FlatOpFieldType::F32(FloatConstraint::NonNegative),
                },
            ],
        },
    ],
};

/// Payload words of `opcode` (excluding the opcode word), `None` when unknown.
#[inline]
pub(crate) const fn op_payload_words(opcode: u32) -> Option<usize> {
    let mut i = 0;
    while i < SVG_PICTURE_CODEC_DESC.ops.len() {
        if SVG_PICTURE_CODEC_DESC.ops[i].opcode == opcode {
            return SVG_PICTURE_CODEC_DESC.ops[i].fixed_words();
        }
        i += 1;
    }
    None
}
