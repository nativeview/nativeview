//! Per-language typed `Row` struct and `decode(table, row)` spellings for Askama table templates.
//!
//! All type/method helpers return `&'static str` and all default-literal helpers return `Copy`
//! [`fmt::Display`] wrappers so table codegen stays within the `CountingAlloc` density ceiling.

use std::fmt;

use nativeview_abi::table::{
    FieldKind, NV_LENGTH_EXT_CALC, NV_LENGTH_EXT_CQB, NV_LENGTH_EXT_CQH, NV_LENGTH_EXT_CQI,
    NV_LENGTH_EXT_CQW, NV_LENGTH_EXT_DVH, NV_LENGTH_EXT_FIT_CONTENT, NV_LENGTH_EXT_LVH,
    NV_LENGTH_EXT_MASK, NV_LENGTH_EXT_MAX_CONTENT, NV_LENGTH_EXT_MIN_CONTENT, NV_LENGTH_EXT_SVH,
    NV_LENGTH_EXT_VH, NV_LENGTH_EXT_VMAX, NV_LENGTH_EXT_VMIN, NV_LENGTH_EXT_VW, NV_LENGTH_TAG_EXT,
    NV_LENGTH_TAG_MASK, NV_LENGTH_TAG_PERCENT, NV_LENGTH_TAG_POINTS,
};

use super::{DefaultVal, FieldModel};
use crate::abi::spell;

// ---------------------------------------------------------------------------
// Identifier escaping for Row field names
// ---------------------------------------------------------------------------

/// Swift property/parameter name (`lowerCamel`, appending `_` only for Swift keywords).
pub fn swift_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "Any", "Self", "as", "break", "case", "catch", "class", "continue", "default", "defer",
        "deinit", "do", "else", "enum", "extension", "fallthrough", "false", "for", "func",
        "guard", "if", "import", "in", "init", "inout", "internal", "is", "let", "nil", "operator",
        "private", "protocol", "public", "repeat", "rethrows", "return", "self", "static",
        "struct", "subscript", "super", "switch", "throw", "throws", "true", "try", "typealias",
        "var", "where", "while",
    ];
    let id = spell::camel(name);
    if RESERVED.contains(&id.as_str()) { format!("{id}_") } else { id }
}

/// Java field/parameter name (`lowerCamel`, appending `_` for Java keywords).
pub fn java_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class",
        "const", "continue", "default", "do", "double", "else", "enum", "extends", "false",
        "final", "finally", "float", "for", "goto", "if", "implements", "import", "instanceof",
        "int", "interface", "long", "native", "new", "null", "package", "private", "protected",
        "public", "return", "short", "static", "strictfp", "super", "switch", "synchronized",
        "this", "throw", "throws", "transient", "true", "try", "void", "volatile", "while",
    ];
    let id = spell::camel(name);
    if RESERVED.contains(&id.as_str()) { format!("{id}_") } else { id }
}

/// Dart field/parameter name (`lowerCamel`, appending `Value` for Dart keywords).
pub fn dart_ident(name: &str) -> String {
    spell::dart::variant(name)
}

/// C/C++ struct field name (`snake_case`, appending `_` for C/C++ keywords).
pub fn c_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "bool", "break",
        "case", "catch", "char", "class", "compl", "const", "constexpr", "continue", "decltype",
        "default", "delete", "do", "double", "else", "enum", "explicit", "export", "extern",
        "false", "float", "for", "friend", "goto", "if", "inline", "int", "long", "mutable",
        "namespace", "new", "noexcept", "not", "not_eq", "nullptr", "operator", "or", "or_eq",
        "private", "protected", "public", "register", "return", "short", "signed", "sizeof",
        "static", "static_assert", "struct", "switch", "template", "this", "thread_local", "throw",
        "true", "try", "typedef", "typename", "union", "unsigned", "using", "virtual", "void",
        "volatile", "while", "xor", "xor_eq",
    ];
    if RESERVED.contains(&name) { format!("{name}_") } else { name.to_owned() }
}

// ---------------------------------------------------------------------------
// Swift
// ---------------------------------------------------------------------------

/// The Swift type of a field in the table's row type.
pub fn swift_type(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (FieldKind::U32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node, false) => "UInt32",
        (FieldKind::U32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node, true) => "UInt32?",
        (FieldKind::I32, false) => "Int32",
        (FieldKind::I32, true) => "Int32?",
        (FieldKind::F32, false) => "Float",
        (FieldKind::F32, true) => "Float?",
        (FieldKind::Bool, false) => "Bool",
        (FieldKind::Bool, true) => "Bool?",
        (FieldKind::Color, false) => "Rgba",
        (FieldKind::Color, true) => "Rgba?",
        (FieldKind::Length, false) => "LengthValue",
        (FieldKind::Length, true) => "LengthValue?",
        (FieldKind::GridLine, false) => "GridLineValue",
        (FieldKind::GridLine, true) => "GridLineValue?",
        (FieldKind::Str, _) => "StrSpan",
        (FieldKind::U64, _) => "UInt64",
        (FieldKind::I64, _) => "Int64",
        (FieldKind::F64, _) => "Double",
    }
}

/// The Swift reader method that decodes a field.
pub fn swift_method(f: &FieldModel<'_>) -> &'static str {
    match f.desc.kind {
        FieldKind::U32 => "u32",
        FieldKind::I32 => "i32",
        FieldKind::F32 => "f32",
        FieldKind::Bool => "bool",
        FieldKind::Enum => "enumValue",
        FieldKind::Color => "color",
        FieldKind::Length => "length",
        FieldKind::Str => "str",
        FieldKind::Resource => "resource",
        FieldKind::Node => "node",
        FieldKind::U64 => "u64",
        FieldKind::I64 => "i64",
        FieldKind::F64 => "f64",
        FieldKind::GridLine => "gridLine",
    }
}

/// Displays a field's default value as a Swift literal.
#[derive(Clone, Copy)]
pub struct SwiftDefault(DefaultVal);

impl fmt::Display for SwiftDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            DefaultVal::None => f.write_str("nil"),
            DefaultVal::U32(v) => write!(f, "{v}"),
            DefaultVal::I32(v) => write!(f, "{v}"),
            DefaultVal::F32(v) => write_f32_swift(f, v),
            DefaultVal::Bool(b) => f.write_str(if b { "true" } else { "false" }),
            DefaultVal::Color(w) => write!(f, "Rgba(packed: 0x{w:08X})"),
            DefaultVal::Length(w) => write!(f, "LengthValue(word: 0x{w:08X})"),
            DefaultVal::GridLine(w) => write!(f, "GridLineValue(word: 0x{w:04X})"),
            DefaultVal::Str(off, len) => write!(f, "StrSpan(offset: {off}, len: {len})"),
            DefaultVal::U64(v) => write!(f, "{v}"),
            DefaultVal::I64(v) => write!(f, "{v}"),
            DefaultVal::F64(v) => write_f64_swift(f, v),
        }
    }
}

/// The Swift literal of a field's default value.
pub fn swift_default(f: &FieldModel<'_>) -> SwiftDefault {
    SwiftDefault(f.default)
}

fn write_f32_swift(f: &mut fmt::Formatter<'_>, v: f32) -> fmt::Result {
    if v.is_nan() {
        f.write_str("Float.nan")
    } else if v == f32::INFINITY {
        f.write_str("Float.infinity")
    } else if v == f32::NEG_INFINITY {
        f.write_str("-Float.infinity")
    } else {
        write!(f, "{v:?}")
    }
}

fn write_f64_swift(f: &mut fmt::Formatter<'_>, v: f64) -> fmt::Result {
    if v.is_nan() {
        f.write_str("Double.nan")
    } else if v == f64::INFINITY {
        f.write_str("Double.infinity")
    } else if v == f64::NEG_INFINITY {
        f.write_str("-Double.infinity")
    } else {
        write!(f, "{v:?}")
    }
}

// ---------------------------------------------------------------------------
// Java
// ---------------------------------------------------------------------------

/// The Java type of a field in the table's row type.
pub fn java_type(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (
            FieldKind::U32
            | FieldKind::I32
            | FieldKind::Enum
            | FieldKind::Resource
            | FieldKind::Node
            | FieldKind::Color
            | FieldKind::Length
            | FieldKind::GridLine,
            false,
        ) => "int",
        (
            FieldKind::U32
            | FieldKind::I32
            | FieldKind::Enum
            | FieldKind::Resource
            | FieldKind::Node
            | FieldKind::Color
            | FieldKind::Length
            | FieldKind::GridLine,
            true,
        ) => "Integer",
        (FieldKind::F32, false) => "float",
        (FieldKind::F32, true) => "Float",
        (FieldKind::Bool, false) => "boolean",
        (FieldKind::Bool, true) => "Boolean",
        (FieldKind::U64 | FieldKind::I64, _) => "long",
        (FieldKind::F64, _) => "double",
        (FieldKind::Str, _) => "int",
    }
}

/// The Java reader method that decodes a field.
pub fn java_method(f: &FieldModel<'_>) -> &'static str {
    match f.desc.kind {
        FieldKind::U32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node => "u32",
        FieldKind::I32 => "i32",
        FieldKind::F32 => "f32",
        FieldKind::Bool => "bool",
        FieldKind::Color => "color",
        FieldKind::Length => "length",
        FieldKind::GridLine => "gridLine",
        FieldKind::U64 => "u64",
        FieldKind::I64 => "i64",
        FieldKind::F64 => "f64",
        FieldKind::Str => "strOffset",
    }
}

/// Displays a field's default value as a Java literal.
#[derive(Clone, Copy)]
pub struct JavaDefault(DefaultVal);

impl fmt::Display for JavaDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            DefaultVal::None => f.write_str("null"),
            DefaultVal::U32(v) => {
                if v > 0x7FFF_FFFF { write!(f, "0x{v:08X}") } else { write!(f, "{v}") }
            }
            DefaultVal::I32(v) => write!(f, "{v}"),
            DefaultVal::F32(v) => {
                if v.is_nan() {
                    f.write_str("Float.NaN")
                } else if v == f32::INFINITY {
                    f.write_str("Float.POSITIVE_INFINITY")
                } else if v == f32::NEG_INFINITY {
                    f.write_str("Float.NEGATIVE_INFINITY")
                } else {
                    write!(f, "{v:?}f")
                }
            }
            DefaultVal::Bool(b) => f.write_str(if b { "true" } else { "false" }),
            DefaultVal::Color(w) | DefaultVal::Length(w) | DefaultVal::GridLine(w) => {
                write!(f, "0x{w:08X}")
            }
            DefaultVal::Str(off, len) => write!(f, "{off}, {len}"),
            DefaultVal::U64(v) => write!(f, "0x{v:016X}L"),
            DefaultVal::I64(v) => write!(f, "{v}L"),
            DefaultVal::F64(v) => {
                if v.is_nan() {
                    f.write_str("Double.NaN")
                } else if v == f64::INFINITY {
                    f.write_str("Double.POSITIVE_INFINITY")
                } else if v == f64::NEG_INFINITY {
                    f.write_str("Double.NEGATIVE_INFINITY")
                } else {
                    write!(f, "{v:?}d")
                }
            }
        }
    }
}

/// The Java literal of a field's default value.
pub fn java_default(f: &FieldModel<'_>) -> JavaDefault {
    JavaDefault(f.default)
}

// ---------------------------------------------------------------------------
// Dart
// ---------------------------------------------------------------------------

/// The Dart type of a field in the table's row type.
pub fn dart_type(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (
            FieldKind::U32 | FieldKind::I32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node,
            false,
        ) => "int",
        (
            FieldKind::U32 | FieldKind::I32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node,
            true,
        ) => "int?",
        (FieldKind::F32, false) => "double",
        (FieldKind::F32, true) => "double?",
        (FieldKind::Bool, false) => "bool",
        (FieldKind::Bool, true) => "bool?",
        (FieldKind::Color, false) => "Rgba",
        (FieldKind::Color, true) => "Rgba?",
        (FieldKind::Length, false) => "LengthValue",
        (FieldKind::Length, true) => "LengthValue?",
        (FieldKind::GridLine, false) => "GridLineValue",
        (FieldKind::GridLine, true) => "GridLineValue?",
        (FieldKind::Str, _) => "(int offset, int len)",
        (FieldKind::U64, _) => "Key64",
        (FieldKind::I64, _) => "int",
        (FieldKind::F64, _) => "double",
    }
}

/// The Dart reader method that decodes a field.
pub fn dart_method(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (FieldKind::U32, false) => "u32",
        (FieldKind::U32, true) => "optU32",
        (FieldKind::I32, false) => "i32",
        (FieldKind::I32, true) => "optI32",
        (FieldKind::F32, false) => "f32",
        (FieldKind::F32, true) => "optF32",
        (FieldKind::Bool, false) => "boolean",
        (FieldKind::Bool, true) => "optBoolean",
        (FieldKind::Enum, false) => "enumValue",
        (FieldKind::Enum, true) => "optEnumValue",
        (FieldKind::Color, false) => "color",
        (FieldKind::Color, true) => "optColor",
        (FieldKind::Length, false) => "length",
        (FieldKind::Length, true) => "optLength",
        (FieldKind::GridLine, false) => "gridLine",
        (FieldKind::GridLine, true) => "optGridLine",
        (FieldKind::Str, _) => "str",
        (FieldKind::Resource, false) => "resource",
        (FieldKind::Resource, true) => "optU32",
        (FieldKind::Node, false) => "node",
        (FieldKind::Node, true) => "optNode",
        (FieldKind::U64, _) => "u64",
        (FieldKind::I64, _) => "i64",
        (FieldKind::F64, _) => "f64",
    }
}

fn decode_length_dart(word: u32) -> (&'static str, f32) {
    match word & NV_LENGTH_TAG_MASK {
        NV_LENGTH_TAG_POINTS => ("points", f32::from_bits(word & !NV_LENGTH_TAG_MASK)),
        NV_LENGTH_TAG_PERCENT => ("percent", f32::from_bits(word & !NV_LENGTH_TAG_MASK)),
        NV_LENGTH_TAG_EXT => {
            let v = f32::from_bits(word & !NV_LENGTH_EXT_MASK);
            match word & NV_LENGTH_EXT_MASK {
                NV_LENGTH_EXT_CQW => ("cqw", v),
                NV_LENGTH_EXT_CQH => ("cqh", v),
                NV_LENGTH_EXT_CQI => ("cqi", v),
                NV_LENGTH_EXT_CQB => ("cqb", v),
                NV_LENGTH_EXT_VW => ("vw", v),
                NV_LENGTH_EXT_VH => ("vh", v),
                NV_LENGTH_EXT_DVH => ("dvh", v),
                NV_LENGTH_EXT_SVH => ("svh", v),
                NV_LENGTH_EXT_LVH => ("lvh", v),
                NV_LENGTH_EXT_VMIN => ("vmin", v),
                NV_LENGTH_EXT_VMAX => ("vmax", v),
                NV_LENGTH_EXT_MIN_CONTENT => ("minContent", 0.0),
                NV_LENGTH_EXT_MAX_CONTENT => ("maxContent", 0.0),
                NV_LENGTH_EXT_FIT_CONTENT => ("fitContent", v),
                NV_LENGTH_EXT_CALC => ("calc", 0.0),
                _ => ("auto", 0.0),
            }
        }
        _ => ("auto", 0.0),
    }
}

fn write_f32_dart(f: &mut fmt::Formatter<'_>, v: f32) -> fmt::Result {
    if v.is_nan() {
        f.write_str("double.nan")
    } else if v == f32::INFINITY {
        f.write_str("double.infinity")
    } else if v == f32::NEG_INFINITY {
        f.write_str("double.negativeInfinity")
    } else {
        write!(f, "{v:?}")
    }
}

/// Displays a field's default value as a Dart literal.
#[derive(Clone, Copy)]
pub struct DartDefault(DefaultVal);

impl DartDefault {
    /// `null` is Dart's implicit default, so spelling it out is an analyzer finding.
    pub fn is_null(&self) -> bool {
        matches!(self.0, DefaultVal::None)
    }
}

impl fmt::Display for DartDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            DefaultVal::None => f.write_str("null"),
            DefaultVal::U32(v) => write!(f, "{v}"),
            DefaultVal::I32(v) => write!(f, "{v}"),
            DefaultVal::F32(v) => write_f32_dart(f, v),
            DefaultVal::Bool(b) => f.write_str(if b { "true" } else { "false" }),
            DefaultVal::Color(w) => write!(f, "const Rgba(0x{w:08X})"),
            DefaultVal::Length(w) => {
                let (unit, val) = decode_length_dart(w);
                write!(f, "const LengthValue(LengthUnit.{unit}, ")?;
                write_f32_dart(f, val)?;
                f.write_str(")")
            }
            DefaultVal::GridLine(w) => {
                let b = w & 0xFFFF;
                let payload = b & 0x3FFF;
                match (b >> 14) & 3 {
                    1 => {
                        let signed = ((payload << 18) as i32) >> 18;
                        write!(f, "const GridLineValue.line({signed})")
                    }
                    2 => write!(f, "const GridLineValue.span({payload})"),
                    _ => f.write_str("const GridLineValue.auto()"),
                }
            }
            DefaultVal::Str(off, len) => write!(f, "({off}, {len})"),
            DefaultVal::U64(v) => {
                let lo = v as u32;
                let hi = (v >> 32) as u32;
                write!(f, "const Key64(0x{lo:08X}, 0x{hi:08X})")
            }
            DefaultVal::I64(v) => write!(f, "{v}"),
            DefaultVal::F64(v) => {
                if v.is_nan() {
                    f.write_str("double.nan")
                } else if v == f64::INFINITY {
                    f.write_str("double.infinity")
                } else if v == f64::NEG_INFINITY {
                    f.write_str("double.negativeInfinity")
                } else {
                    write!(f, "{v:?}")
                }
            }
        }
    }
}

/// The Dart literal of a field's default value.
pub fn dart_default(f: &FieldModel<'_>) -> DartDefault {
    DartDefault(f.default)
}

// ---------------------------------------------------------------------------
// TypeScript
// ---------------------------------------------------------------------------

/// The TypeScript type of a field in the table's row type.
pub fn ts_type(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (
            FieldKind::U32
            | FieldKind::I32
            | FieldKind::F32
            | FieldKind::Enum
            | FieldKind::Color
            | FieldKind::Resource
            | FieldKind::Node,
            false,
        ) => "number",
        (
            FieldKind::U32
            | FieldKind::I32
            | FieldKind::F32
            | FieldKind::Enum
            | FieldKind::Color
            | FieldKind::Resource
            | FieldKind::Node,
            true,
        ) => "number | null",
        (FieldKind::Bool, false) => "boolean",
        (FieldKind::Bool, true) => "boolean | null",
        (FieldKind::Length, false) => "LengthValue",
        (FieldKind::Length, true) => "LengthValue | null",
        (FieldKind::GridLine, false) => "GridLineValue",
        (FieldKind::GridLine, true) => "GridLineValue | null",
        (FieldKind::Str, _) => "{ readonly offset: number; readonly len: number }",
        (FieldKind::U64, _) => "Key64",
        (FieldKind::I64, _) => "bigint",
        (FieldKind::F64, _) => "number",
    }
}

/// The TypeScript reader method that decodes a field.
pub fn ts_method(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (FieldKind::U32, false) => "u32",
        (FieldKind::U32, true) => "optU32",
        (FieldKind::I32, false) => "i32",
        (FieldKind::I32, true) => "optI32",
        (FieldKind::F32, false) => "f32",
        (FieldKind::F32, true) => "optF32",
        (FieldKind::Bool, false) => "bool",
        (FieldKind::Bool, true) => "optBool",
        (FieldKind::Enum, false) => "enumValue",
        (FieldKind::Enum, true) => "optEnum",
        (FieldKind::Color, false) => "color",
        (FieldKind::Color, true) => "optColor",
        (FieldKind::Length, false) => "length",
        (FieldKind::Length, true) => "optLength",
        (FieldKind::GridLine, false) => "gridLine",
        (FieldKind::GridLine, true) => "optGridLine",
        (FieldKind::Str, _) => "str",
        (FieldKind::Resource, false) => "resource",
        (FieldKind::Resource, true) => "optU32",
        (FieldKind::Node, false) => "node",
        (FieldKind::Node, true) => "optNode",
        (FieldKind::U64, _) => "u64",
        (FieldKind::I64, _) => "i64",
        (FieldKind::F64, _) => "f64",
    }
}

// ---------------------------------------------------------------------------
// C / C++
// ---------------------------------------------------------------------------

/// The C type of a field in the table's row type.
pub fn c_type(f: &FieldModel<'_>) -> &'static str {
    match f.desc.kind {
        FieldKind::U32
        | FieldKind::Enum
        | FieldKind::Resource
        | FieldKind::Node
        | FieldKind::Color
        | FieldKind::Length
        | FieldKind::GridLine
        | FieldKind::Str => "uint32_t",
        FieldKind::I32 => "int32_t",
        FieldKind::F32 => "float",
        FieldKind::Bool => "bool",
        FieldKind::U64 => "uint64_t",
        FieldKind::I64 => "int64_t",
        FieldKind::F64 => "double",
    }
}

/// The C++ reader method that decodes a field.
pub fn cpp_method(f: &FieldModel<'_>) -> &'static str {
    match f.desc.kind {
        FieldKind::U32
        | FieldKind::Enum
        | FieldKind::Resource
        | FieldKind::Node
        | FieldKind::Color
        | FieldKind::Length
        | FieldKind::GridLine => "bits",
        FieldKind::I32 => "i32",
        FieldKind::F32 => "f32",
        FieldKind::Bool => "boolean",
        FieldKind::U64 => "u64",
        FieldKind::I64 => "i64",
        FieldKind::F64 => "f64",
        FieldKind::Str => "str",
    }
}

/// Displays a field's default value as a C literal.
#[derive(Clone, Copy)]
pub struct CDefault {
    kind: FieldKind,
    val: DefaultVal,
}

impl fmt::Display for CDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.val {
            DefaultVal::None => match self.kind {
                FieldKind::I32 => f.write_str("0"),
                FieldKind::F32 => f.write_str("0.0f"),
                FieldKind::Bool => f.write_str("false"),
                FieldKind::U64 => f.write_str("0ULL"),
                FieldKind::I64 => f.write_str("0LL"),
                FieldKind::F64 => f.write_str("0.0"),
                _ => f.write_str("0u"),
            },
            DefaultVal::U32(v) => write!(f, "{v}u"),
            DefaultVal::I32(v) => {
                if v == i32::MIN {
                    f.write_str("(-2147483647 - 1)")
                } else {
                    write!(f, "{v}")
                }
            }
            DefaultVal::F32(v) => {
                if v.is_nan() {
                    f.write_str("std::numeric_limits<float>::quiet_NaN()")
                } else if v == f32::INFINITY {
                    f.write_str("std::numeric_limits<float>::infinity()")
                } else if v == f32::NEG_INFINITY {
                    f.write_str("-std::numeric_limits<float>::infinity()")
                } else {
                    write!(f, "{v:?}f")
                }
            }
            DefaultVal::Bool(b) => f.write_str(if b { "true" } else { "false" }),
            DefaultVal::Color(w) | DefaultVal::Length(w) | DefaultVal::GridLine(w) => {
                write!(f, "0x{w:08X}u")
            }
            DefaultVal::Str(off, _) => write!(f, "{off}u"),
            DefaultVal::U64(v) => write!(f, "0x{v:016X}ULL"),
            DefaultVal::I64(v) => {
                if v == i64::MIN {
                    f.write_str("(-9223372036854775807LL - 1LL)")
                } else {
                    write!(f, "{v}LL")
                }
            }
            DefaultVal::F64(v) => {
                if v.is_nan() {
                    f.write_str("std::numeric_limits<double>::quiet_NaN()")
                } else if v == f64::INFINITY {
                    f.write_str("std::numeric_limits<double>::infinity()")
                } else if v == f64::NEG_INFINITY {
                    f.write_str("-std::numeric_limits<double>::infinity()")
                } else {
                    write!(f, "{v:?}")
                }
            }
        }
    }
}

/// The C literal of a field's default value.
pub fn c_default(f: &FieldModel<'_>) -> CDefault {
    CDefault { kind: f.desc.kind, val: f.default }
}

/// Whether a field has a default value, as a C literal.
pub fn c_has_default(f: &FieldModel<'_>) -> &'static str {
    if matches!(f.default, DefaultVal::None) { "false" } else { "true" }
}

/// The byte offset of a string default in the table's default text.
pub fn c_str_offset(f: &FieldModel<'_>) -> u32 {
    match f.default {
        DefaultVal::Str(off, _) => off,
        _ => 0,
    }
}

/// The byte length of a string default.
pub fn c_str_len(f: &FieldModel<'_>) -> u32 {
    match f.default {
        DefaultVal::Str(_, len) => len,
        _ => 0,
    }
}
