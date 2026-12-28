//! Per-language typed `Row` struct and `decode(table, row)` spellings for Askama table templates.
//!
//! All type/method helpers return `&'static str` and all default-literal helpers return `Copy`
//! [`fmt::Display`] wrappers so table codegen stays within the `CountingAlloc` density ceiling.

use std::fmt;

use nativeview_abi::table::FieldKind;

pub use super::spellings::{
    CDefault, DartDefault, c_default, c_has_default, c_str_len, c_str_offset, c_type, cpp_method,
    dart_default, dart_method, dart_type, ts_method, ts_type,
};
use super::{DefaultVal, FieldModel};
use crate::abi::spell;

// ---------------------------------------------------------------------------
// Identifier escaping for Row field names
// ---------------------------------------------------------------------------

/// Swift property/parameter name (`lowerCamel`, appending `_` only for Swift keywords).
pub fn swift_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "Any",
        "Self",
        "as",
        "break",
        "case",
        "catch",
        "class",
        "continue",
        "default",
        "defer",
        "deinit",
        "do",
        "else",
        "enum",
        "extension",
        "fallthrough",
        "false",
        "for",
        "func",
        "guard",
        "if",
        "import",
        "in",
        "init",
        "inout",
        "internal",
        "is",
        "let",
        "nil",
        "operator",
        "private",
        "protocol",
        "public",
        "repeat",
        "rethrows",
        "return",
        "self",
        "static",
        "struct",
        "subscript",
        "super",
        "switch",
        "throw",
        "throws",
        "true",
        "try",
        "typealias",
        "var",
        "where",
        "while",
    ];
    let id = spell::camel(name);
    if RESERVED.contains(&id.as_str()) {
        format!("{id}_")
    } else {
        id
    }
}

/// Java field/parameter name (`lowerCamel`, appending `_` for Java keywords).
pub fn java_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "abstract",
        "assert",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "double",
        "else",
        "enum",
        "extends",
        "false",
        "final",
        "finally",
        "float",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "int",
        "interface",
        "long",
        "native",
        "new",
        "null",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "short",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "true",
        "try",
        "void",
        "volatile",
        "while",
    ];
    let id = spell::camel(name);
    if RESERVED.contains(&id.as_str()) {
        format!("{id}_")
    } else {
        id
    }
}

/// Dart field/parameter name (`lowerCamel`, appending `Value` for Dart keywords).
pub fn dart_ident(name: &str) -> String {
    spell::dart::variant(name)
}

/// C/C++ struct field name (`snake_case`, appending `_` for C/C++ keywords).
pub fn c_ident(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "alignas",
        "alignof",
        "and",
        "and_eq",
        "asm",
        "auto",
        "bitand",
        "bitor",
        "bool",
        "break",
        "case",
        "catch",
        "char",
        "class",
        "compl",
        "const",
        "constexpr",
        "continue",
        "decltype",
        "default",
        "delete",
        "do",
        "double",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "false",
        "float",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "int",
        "long",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "not",
        "not_eq",
        "nullptr",
        "operator",
        "or",
        "or_eq",
        "private",
        "protected",
        "public",
        "register",
        "return",
        "short",
        "signed",
        "sizeof",
        "static",
        "static_assert",
        "struct",
        "switch",
        "template",
        "this",
        "thread_local",
        "throw",
        "true",
        "try",
        "typedef",
        "typename",
        "union",
        "unsigned",
        "using",
        "virtual",
        "void",
        "volatile",
        "while",
        "xor",
        "xor_eq",
    ];
    if RESERVED.contains(&name) {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

// ---------------------------------------------------------------------------
// Swift
// ---------------------------------------------------------------------------

/// Returns the Swift property type spelling for `f`.
pub fn swift_type(f: &FieldModel<'_>) -> &'static str {
    match (f.desc.kind, f.is_optional()) {
        (FieldKind::U32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node, false) => {
            "UInt32"
        }
        (FieldKind::U32 | FieldKind::Enum | FieldKind::Resource | FieldKind::Node, true) => {
            "UInt32?"
        }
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

pub(super) struct FieldMethodNames {
    pub(super) swift: &'static str,
    pub(super) java: &'static str,
    pub(super) dart: &'static str,
    pub(super) dart_opt: &'static str,
    pub(super) ts: &'static str,
    pub(super) ts_opt: &'static str,
}

pub(super) const fn field_method_names(kind: FieldKind) -> FieldMethodNames {
    const fn m(
        swift: &'static str,
        java: &'static str,
        dart: &'static str,
        dart_opt: &'static str,
        ts: &'static str,
        ts_opt: &'static str,
    ) -> FieldMethodNames {
        FieldMethodNames {
            swift,
            java,
            dart,
            dart_opt,
            ts,
            ts_opt,
        }
    }
    match kind {
        FieldKind::U32 => m("u32", "u32", "u32", "optU32", "u32", "optU32"),
        FieldKind::I32 => m("i32", "i32", "i32", "optI32", "i32", "optI32"),
        FieldKind::F32 => m("f32", "f32", "f32", "optF32", "f32", "optF32"),
        FieldKind::Bool => m("bool", "bool", "boolean", "optBoolean", "bool", "optBool"),
        FieldKind::Enum => m(
            "enumValue",
            "u32",
            "enumValue",
            "optEnumValue",
            "enumValue",
            "optEnum",
        ),
        FieldKind::Color => m("color", "color", "color", "optColor", "color", "optColor"),
        FieldKind::Length => m(
            "length",
            "length",
            "length",
            "optLength",
            "length",
            "optLength",
        ),
        FieldKind::Str => m("str", "strOffset", "str", "str", "str", "str"),
        FieldKind::Resource => m(
            "resource", "u32", "resource", "optU32", "resource", "optU32",
        ),
        FieldKind::Node => m("node", "u32", "node", "optNode", "node", "optNode"),
        FieldKind::U64 => m("u64", "u64", "u64", "u64", "u64", "u64"),
        FieldKind::I64 => m("i64", "i64", "i64", "i64", "i64", "i64"),
        FieldKind::F64 => m("f64", "f64", "f64", "f64", "f64", "f64"),
        FieldKind::GridLine => m(
            "gridLine",
            "gridLine",
            "gridLine",
            "optGridLine",
            "gridLine",
            "optGridLine",
        ),
    }
}

/// Returns the Swift `TableReader` decode method name for `f`.
pub fn swift_method(f: &FieldModel<'_>) -> &'static str {
    field_method_names(f.desc.kind).swift
}

/// [`fmt::Display`] adapter formatting a field's [`DefaultVal`] as a Swift literal.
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

/// Returns a zero-allocation Swift default-value literal formatter for `f`.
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

/// Returns the Java field type spelling for `f` (boxed when optional).
pub fn java_type(f: &FieldModel<'_>) -> &'static str {
    use FieldKind::*;
    match (f.desc.kind, f.is_optional()) {
        (U32 | I32 | Enum | Resource | Node | Color | Length | GridLine, false) => "int",
        (U32 | I32 | Enum | Resource | Node | Color | Length | GridLine, true) => "Integer",
        (F32, false) => "float",
        (F32, true) => "Float",
        (Bool, false) => "boolean",
        (Bool, true) => "Boolean",
        (U64 | I64, _) => "long",
        (F64, _) => "double",
        (Str, _) => "int",
    }
}

/// Returns the Java `TableReader` decode method name for `f`.
pub fn java_method(f: &FieldModel<'_>) -> &'static str {
    field_method_names(f.desc.kind).java
}

/// [`fmt::Display`] adapter formatting a field's [`DefaultVal`] as a Java literal.
#[derive(Clone, Copy)]
pub struct JavaDefault(DefaultVal);

impl fmt::Display for JavaDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            DefaultVal::None => f.write_str("null"),
            DefaultVal::U32(v) => {
                if v > 0x7FFF_FFFF {
                    write!(f, "0x{v:08X}")
                } else {
                    write!(f, "{v}")
                }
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

/// Returns a zero-allocation Java default-value literal formatter for `f`.
pub fn java_default(f: &FieldModel<'_>) -> JavaDefault {
    JavaDefault(f.default)
}
