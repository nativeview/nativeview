//! Dart, TypeScript, and C/C++ typed `Row` spellings and default-literal formatters.

use std::fmt;

use nativeview_abi::table::{
    FieldKind, NV_LENGTH_EXT_CALC, NV_LENGTH_EXT_CQB, NV_LENGTH_EXT_CQH, NV_LENGTH_EXT_CQI,
    NV_LENGTH_EXT_CQW, NV_LENGTH_EXT_DVH, NV_LENGTH_EXT_FIT_CONTENT, NV_LENGTH_EXT_LVH,
    NV_LENGTH_EXT_MASK, NV_LENGTH_EXT_MAX_CONTENT, NV_LENGTH_EXT_MIN_CONTENT, NV_LENGTH_EXT_SVH,
    NV_LENGTH_EXT_VH, NV_LENGTH_EXT_VMAX, NV_LENGTH_EXT_VMIN, NV_LENGTH_EXT_VW, NV_LENGTH_TAG_EXT,
    NV_LENGTH_TAG_MASK, NV_LENGTH_TAG_PERCENT, NV_LENGTH_TAG_POINTS,
};

use super::row::field_method_names;
use super::{DefaultVal, FieldModel};

// ---------------------------------------------------------------------------
// Dart
// ---------------------------------------------------------------------------

/// Returns the Dart field type spelling for `f`.
pub fn dart_type(f: &FieldModel<'_>) -> &'static str {
    use FieldKind::*;
    match (f.desc.kind, f.is_optional()) {
        (U32 | I32 | Enum | Resource | Node, false) => "int",
        (U32 | I32 | Enum | Resource | Node, true) => "int?",
        (F32, false) => "double",
        (F32, true) => "double?",
        (Bool, false) => "bool",
        (Bool, true) => "bool?",
        (Color, false) => "Rgba",
        (Color, true) => "Rgba?",
        (Length, false) => "LengthValue",
        (Length, true) => "LengthValue?",
        (GridLine, false) => "GridLineValue",
        (GridLine, true) => "GridLineValue?",
        (Str, _) => "(int offset, int len)",
        (U64, _) => "Key64",
        (I64, _) => "int",
        (F64, _) => "double",
    }
}

/// Returns the Dart `TableReader` decode method name for `f`.
pub fn dart_method(f: &FieldModel<'_>) -> &'static str {
    let names = field_method_names(f.desc.kind);
    if f.is_optional() {
        names.dart_opt
    } else {
        names.dart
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

/// [`fmt::Display`] adapter formatting a field's [`DefaultVal`] as a Dart literal.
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

/// Returns a zero-allocation Dart default-value literal formatter for `f`.
pub fn dart_default(f: &FieldModel<'_>) -> DartDefault {
    DartDefault(f.default)
}

// ---------------------------------------------------------------------------
// TypeScript
// ---------------------------------------------------------------------------

/// Returns the TypeScript property type spelling for `f`.
pub fn ts_type(f: &FieldModel<'_>) -> &'static str {
    use FieldKind::*;
    match (f.desc.kind, f.is_optional()) {
        (U32 | I32 | F32 | Enum | Color | Resource | Node, false) => "number",
        (U32 | I32 | F32 | Enum | Color | Resource | Node, true) => "number | null",
        (Bool, false) => "boolean",
        (Bool, true) => "boolean | null",
        (Length, false) => "LengthValue",
        (Length, true) => "LengthValue | null",
        (GridLine, false) => "GridLineValue",
        (GridLine, true) => "GridLineValue | null",
        (Str, _) => "{ readonly offset: number; readonly len: number }",
        (U64, _) => "Key64",
        (I64, _) => "bigint",
        (F64, _) => "number",
    }
}

/// Returns the TypeScript `TableReader` decode method name for `f`.
pub fn ts_method(f: &FieldModel<'_>) -> &'static str {
    let names = field_method_names(f.desc.kind);
    if f.is_optional() {
        names.ts_opt
    } else {
        names.ts
    }
}

// ---------------------------------------------------------------------------
// C / C++
// ---------------------------------------------------------------------------

/// Returns the C/C++ struct field type spelling for `f`.
pub fn c_type(f: &FieldModel<'_>) -> &'static str {
    use FieldKind::*;
    match f.desc.kind {
        U32 | Enum | Resource | Node | Color | Length | GridLine | Str => "uint32_t",
        I32 => "int32_t",
        F32 => "float",
        Bool => "bool",
        U64 => "uint64_t",
        I64 => "int64_t",
        F64 => "double",
    }
}

/// Returns the C++ `TableReader` decode method name for `f`.
pub fn cpp_method(f: &FieldModel<'_>) -> &'static str {
    use FieldKind::*;
    match f.desc.kind {
        U32 | Enum | Resource | Node | Color | Length | GridLine => "bits",
        I32 => "i32",
        F32 => "f32",
        Bool => "boolean",
        U64 => "u64",
        I64 => "i64",
        F64 => "f64",
        Str => "str",
    }
}

/// [`fmt::Display`] adapter formatting a field's [`DefaultVal`] as a C++ literal.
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

/// Returns a zero-allocation C++ default-value literal formatter for `f`.
pub fn c_default(f: &FieldModel<'_>) -> CDefault {
    CDefault {
        kind: f.desc.kind,
        val: f.default,
    }
}

/// Returns `"true"` when `f` has a present default value, or `"false"` for `DefaultVal::None`.
pub fn c_has_default(f: &FieldModel<'_>) -> &'static str {
    if matches!(f.default, DefaultVal::None) {
        "false"
    } else {
        "true"
    }
}

/// Returns the default string-arena byte offset for a `Str` field (`0` otherwise).
pub fn c_str_offset(f: &FieldModel<'_>) -> u32 {
    match f.default {
        DefaultVal::Str(off, _) => off,
        _ => 0,
    }
}

/// Returns the default string-arena byte length for a `Str` field (`0` otherwise).
pub fn c_str_len(f: &FieldModel<'_>) -> u32 {
    match f.default {
        DefaultVal::Str(_, len) => len,
        _ => 0,
    }
}
